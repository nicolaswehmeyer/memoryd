//! Vectors in the background, so that storing text never waits for a model.

use std::fmt;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::db::lock;
use crate::{Embedder, Error, Result, Store};

/// Passages of one step. Small, so that a stop does not wait for long and a search finds the first ones soon.
const STEP: usize = 16;
/// The longest pause after a failure.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// The shortest interval, so that no setting makes the worker run without a pause.
const SHORTEST_INTERVAL: Duration = Duration::from_millis(10);

/// When an [`EmbeddingWorker`] works.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerOptions {
    /// How long it waits after a write for more of them, so that a few turns in a row are embedded together. 200
    /// milliseconds by default.
    pub delay: Duration,
    /// How often it looks for text that another process has stored, and the first pause after a failure, which then
    /// doubles up to a minute. 5 seconds by default. Less than 10 milliseconds counts as that much.
    pub interval: Duration,
}

impl Default for WorkerOptions {
    fn default() -> Self {
        Self {
            delay: Duration::from_millis(200),
            interval: Duration::from_secs(5),
        }
    }
}

impl WorkerOptions {
    /// Sets [`delay`](Self::delay).
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// Sets [`interval`](Self::interval).
    pub fn interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }
}

/// What an [`EmbeddingWorker`] has done.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WorkerStatus {
    /// Passages that got a vector.
    pub embedded: u64,
    /// Whether nothing was pending when it last looked, and nothing was written since. A write that it noticed while it was
    /// at work can count as one since then until it looks again, which it does at once.
    /// [`EmbeddingWorker::wait_until_idle`] does not have to wait for that.
    pub is_idle: bool,
    /// Why the last attempt failed; `None` when it did not. The worker tries again by itself, except after a panic of the
    /// embedder, which ends it.
    pub last_error: Option<String>,
}

/// A thread that gives new text its vectors.
///
/// Storing text only writes it. The worker notices a write of the same [`Store`], and after a while those of other
/// processes, and embeds what is pending in small steps. Until then the text is found by its words. When the model fails,
/// it tries again later.
///
/// It ends when it is dropped, after the step it is in, and when the store is closed.
///
/// ```
/// use std::sync::Arc;
/// use memoryd::{Embedder, EmbeddingWorker, ModelError, Options, Store, Turn, WorkerOptions};
/// # use std::time::Duration;
/// # struct Letters;
/// # impl Embedder for Letters {
/// #     fn model(&self) -> &str { "letters" }
/// #     fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
/// #         texts.iter().map(|text| self.embed_query(text)).collect()
/// #     }
/// #     fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> { Ok(vec![text.len() as f32]) }
/// # }
/// # let my_model = Letters;
///
/// # let directory = tempfile::tempdir().unwrap();
/// # let path = directory.path().join("memory.db");
/// let store = Arc::new(Store::open(path, Options::default())?);
/// let worker = EmbeddingWorker::start(Arc::clone(&store), Arc::new(my_model), WorkerOptions::default());
/// store.put_turns("standup", &[Turn::new("user", "The export is slow again.")])?;
///
/// // Nobody has to wait for it; a test may.
/// assert!(worker.wait_until_idle(Duration::from_secs(60)));
/// assert_eq!(worker.status().embedded, 1);
/// # Ok::<(), memoryd::Error>(())
/// ```
pub struct EmbeddingWorker {
    shared: Arc<Shared>,
    store: Arc<Store>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for EmbeddingWorker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EmbeddingWorker")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Shared {
    status: Mutex<Progress>,
    /// Told when the worker has nothing left to do, or ends.
    changed: Condvar,
}

#[derive(Default)]
struct Progress {
    status: WorkerStatus,
    /// The number of writes the store had when nothing was pending.
    seen: u64,
    is_stopped: bool,
    has_ended: bool,
}

impl EmbeddingWorker {
    /// Starts with what is pending now.
    ///
    /// Two workers on one store do some work twice and no harm.
    pub fn start(
        store: Arc<Store>,
        embedder: Arc<dyn Embedder + Send + Sync>,
        options: WorkerOptions,
    ) -> Self {
        let shared = Arc::<Shared>::default();
        let thread = {
            let (shared, store) = (Arc::clone(&shared), Arc::clone(&store));
            thread::Builder::new()
                .name("memoryd-embedding".to_owned())
                .spawn(move || run(&shared, &store, &*embedder, &options))
        };
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                let mut progress = lock(&shared.status);
                progress.status.last_error = Some(error.to_string());
                progress.has_ended = true;
                drop(progress);
                None
            }
        };
        Self {
            shared,
            store,
            thread: Mutex::new(thread),
        }
    }

    /// What it has done so far.
    pub fn status(&self) -> WorkerStatus {
        let writes = self.store.writes().now().writes;
        let progress = lock(&self.shared.status);
        WorkerStatus {
            is_idle: progress.status.is_idle && progress.seen == writes,
            ..progress.status.clone()
        }
    }

    /// Waits until everything that is stored now has a vector. Returns false after `patience`, or as soon as the worker is
    /// stopped or has ended.
    pub fn wait_until_idle(&self, patience: Duration) -> bool {
        let begun = Instant::now();
        let writes = self.store.writes().now().writes;
        let mut progress = lock(&self.shared.status);
        loop {
            if progress.status.is_idle && progress.seen >= writes {
                return true;
            }
            let left = patience.saturating_sub(begun.elapsed());
            if left.is_zero() || progress.has_ended || progress.is_stopped {
                return false;
            }
            progress = self
                .shared
                .changed
                .wait_timeout(progress, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Ends the thread after the step it is in, and returns what it has done. Whoever waits for the worker stops waiting.
    /// Dropping the worker does the same.
    ///
    /// Called by the model itself it only asks for the end, because the step cannot wait for itself.
    pub fn stop(&self) -> WorkerStatus {
        lock(&self.shared.status).is_stopped = true;
        self.shared.changed.notify_all();
        self.store.writes().interrupt();
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread
            // The model may hold the last handle to the worker. A thread cannot wait for itself.
            && thread.thread().id() != thread::current().id()
        {
            // A model that panicked has said so already.
            let _ = thread.join();
        }
        self.status()
    }
}

impl Drop for EmbeddingWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Marks the end of the thread, however it ends.
struct Ending<'a>(&'a Shared);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        let mut progress = lock(&self.0.status);
        progress.has_ended = true;
        if thread::panicking() {
            let what = "the embedder panicked, and the worker has ended";
            progress.status.last_error = Some(what.to_owned());
        }
        drop(progress);
        self.0.changed.notify_all();
    }
}

fn run(shared: &Shared, store: &Store, embedder: &dyn Embedder, options: &WorkerOptions) {
    let _ending = Ending(shared);
    let interval = options.interval.max(SHORTEST_INTERVAL);
    let mut pause = interval;
    loop {
        // Taken before the look at `is_stopped`, so that a stop right after it ends the wait below.
        let now = store.writes().now();
        if lock(&shared.status).is_stopped {
            return;
        }
        match embed(shared, store, embedder) {
            Ok(steps) => {
                // Its own writes are nothing new to it.
                let now = Moment {
                    writes: now.writes + steps,
                    ..now
                };
                pause = interval;
                let mut progress = lock(&shared.status);
                if progress.is_stopped {
                    // There may be more to do.
                    return;
                }
                progress.status.last_error = None;
                progress.status.is_idle = true;
                progress.seen = now.writes;
                drop(progress);
                shared.changed.notify_all();
                if store.writes().wait_for_next(now, interval) {
                    store.writes().sleep(now, options.delay);
                }
            }
            Err(Error::Closed) => return,
            Err(error) => {
                let mut progress = lock(&shared.status);
                progress.status.last_error = Some(error.to_string());
                progress.status.is_idle = false;
                drop(progress);
                store.writes().sleep(now, pause);
                pause = pause.saturating_mul(2).min(LONGEST_PAUSE);
            }
        }
    }
}

/// Embeds until nothing is pending or somebody wants an end. Returns how many writes that took.
fn embed(shared: &Shared, store: &Store, embedder: &dyn Embedder) -> Result<u64> {
    let mut steps = 0;
    while !lock(&shared.status).is_stopped
        && let Some(embedded) = store.embed_some(embedder, STEP)?
    {
        let mut progress = lock(&shared.status);
        progress.status.embedded += embedded as u64;
        progress.status.is_idle = false;
        steps += 1;
    }
    Ok(steps)
}

/// Counts the writes of a store and wakes who waits for one.
#[derive(Default)]
pub(crate) struct Writes {
    state: Mutex<Moment>,
    changed: Condvar,
}

#[derive(Clone, Copy, Default)]
struct Moment {
    writes: u64,
    /// Raised to end every wait that began before.
    interruptions: u64,
}

impl Writes {
    pub(crate) fn add(&self) {
        lock(&self.state).writes += 1;
        self.changed.notify_all();
    }

    /// Ends every wait.
    pub(crate) fn interrupt(&self) {
        lock(&self.state).interruptions += 1;
        self.changed.notify_all();
    }

    fn now(&self) -> Moment {
        *lock(&self.state)
    }

    /// Returns whether there was a write or an interruption since then, before the end of `patience`.
    fn wait_for_next(&self, since: Moment, patience: Duration) -> bool {
        let nothing = |now: &mut Moment| {
            now.writes == since.writes && now.interruptions == since.interruptions
        };
        let waited = self
            .changed
            .wait_timeout_while(lock(&self.state), patience, nothing);
        !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
    }

    /// Lets time pass, unless there is an interruption since then.
    fn sleep(&self, since: Moment, time: Duration) {
        let undisturbed = |now: &mut Moment| now.interruptions == since.interruptions;
        let waited = self
            .changed
            .wait_timeout_while(lock(&self.state), time, undisturbed);
        drop(waited);
    }
}
