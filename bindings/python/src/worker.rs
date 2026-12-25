//! The worker of the library, whose thread calls the embedder and so needs the interpreter.
//!
//! Whoever waits for that thread has to let go of the interpreter before, and the thread has to end before the interpreter
//! does.

use std::mem;
use std::process;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread::{self, ThreadId};
use std::time::Duration;

use memoryd::{Embedder, ModelError, WorkerOptions, WorkerStatus};
use pyo3::prelude::*;

use crate::input::FromPython;
use crate::model::PyEmbedder;
use crate::output::ToPython;
use crate::store::{Arg, Returned, Store};

/// How long a wait goes on before it looks for Ctrl-C.
const GLANCE: Duration = Duration::from_millis(50);

/// The workers to stop when the interpreter exits.
static RUNNING: Mutex<Vec<Weak<Handle>>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the thread of a worker is done with Python.
#[derive(Default)]
struct End {
    is_reached: Mutex<bool>,
    changed: Condvar,
    thread: OnceLock<ThreadId>,
}

impl End {
    fn wait(&self) {
        // The embedder can stop its own worker. A thread cannot wait for itself.
        if self.thread.get() == Some(&thread::current().id()) {
            return;
        }
        let waited = self
            .changed
            .wait_while(lock(&self.is_reached), |is_reached| !*is_reached);
        drop(waited);
    }
}

/// Belongs to the thread of the worker, which drops it as the last thing that has to do with Python.
struct WorkerEmbedder {
    embedder: PyEmbedder,
    end: Arc<End>,
}

impl Embedder for WorkerEmbedder {
    fn model(&self) -> &str {
        self.embedder.model()
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.end.thread.get_or_init(|| thread::current().id());
        self.embedder.embed_passages(texts)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        self.embedder.embed_query(text)
    }

    fn min_similarity(&self) -> Option<f64> {
        self.embedder.min_similarity()
    }
}

impl Drop for WorkerEmbedder {
    fn drop(&mut self) {
        *lock(&self.end.is_reached) = true;
        self.end.changed.notify_all();
    }
}

struct Handle {
    worker: Arc<memoryd::EmbeddingWorker>,
    end: Arc<End>,
    process: u32,
}

impl Handle {
    /// Returns when the thread is done with Python. Not to be called while attached to the interpreter.
    fn stop(&self) -> WorkerStatus {
        if self.process != process::id() {
            // A fork has no copy of the thread, and dropping the worker there would wait for it forever.
            mem::forget(Arc::clone(&self.worker));
            return self.worker.status();
        }
        self.worker.stop();
        // Only the first stop waits for the thread, and none does when the embedder was the first.
        self.end.wait();
        self.worker.status()
    }
}

/// Stops the workers before the interpreter goes, because a thread that calls Python after that can bring the process down.
pub fn stop_at_exit(py: Python<'_>) -> PyResult<()> {
    let stop = wrap_pyfunction!(stop_all, py)?;
    py.import("atexit")?.call_method1("register", (stop,))?;
    Ok(())
}

#[pyfunction]
fn stop_all(py: Python<'_>) {
    let running = mem::take(&mut *lock(&RUNNING));
    py.detach(|| {
        for worker in running.iter().filter_map(Weak::upgrade) {
            worker.stop();
        }
    });
}

/// A thread that gives new text its vectors.
///
/// Storing text only writes it. The worker notices a write of the same :class:`Store`, and after a while those of other
/// processes, and embeds what is pending in small steps. Until then the text is found by its words. When the model fails,
/// it tries again later.
///
/// :meth:`start` creates one. It ends after the step it is in when it is stopped, when the block it is the context
/// manager of ends, when nothing refers to it any more, when the store is closed, and when the interpreter exits.
#[pyclass(frozen, module = "memoryd")]
pub struct EmbeddingWorker(Arc<Handle>);

#[pymethods]
impl EmbeddingWorker {
    /// Starts with what is pending now.
    ///
    /// The embedder is called in a thread of its own. Two workers on one store do some work twice and no harm.
    #[staticmethod]
    #[pyo3(signature = (store, embedder, options = None))]
    fn start(
        store: &Bound<'_, Store>,
        embedder: Arg<PyEmbedder>,
        options: Option<Arg<WorkerOptions>>,
    ) -> Self {
        let options = options.map(|options| options.0).unwrap_or_default();
        let end = Arc::<End>::default();
        let embedder = WorkerEmbedder {
            embedder: embedder.0,
            end: Arc::clone(&end),
        };
        let store = Arc::clone(&store.get().0);
        let worker = memoryd::EmbeddingWorker::start(store, Arc::new(embedder), options);
        let handle = Arc::new(Handle {
            worker: Arc::new(worker),
            end,
            process: process::id(),
        });
        let mut running = lock(&RUNNING);
        running.retain(|worker| worker.strong_count() > 0);
        running.push(Arc::downgrade(&handle));
        drop(running);
        Self(handle)
    }

    /// What it has done so far.
    fn status<'py>(&self, py: Python<'py>) -> Returned<'py> {
        // The thread can need the interpreter to write down an exception, while it keeps the status to itself.
        py.detach(|| self.0.worker.status()).to_python(py)
    }

    /// Waits until everything that is stored now has a vector.
    ///
    /// Returns false after ``patience``, in seconds, or as soon as the worker is stopped or has ended.
    fn wait_until_idle(&self, py: Python<'_>, patience: &Bound<'_, PyAny>) -> PyResult<bool> {
        let patience = Duration::from_python(patience, "patience")?;
        let (done, mut answer) = mpsc::channel();
        let worker = Arc::clone(&self.0.worker);
        // In a thread of its own, so that this one can look for Ctrl-C. After that it goes on until the worker is stopped.
        thread::Builder::new()
            .name("memoryd-wait".to_owned())
            .spawn(move || done.send(worker.wait_until_idle(patience)))?;
        loop {
            // Exclusively, because a receiver cannot be shared with the part that runs detached.
            let answer = &mut answer;
            match py.detach(move || answer.recv_timeout(GLANCE)) {
                Ok(is_idle) => return Ok(is_idle),
                Err(RecvTimeoutError::Timeout) => py.check_signals()?,
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
            }
        }
    }

    /// Ends the thread after the step it is in, waits for that, and returns what it has done.
    ///
    /// Whoever waits for the worker stops waiting. Stopping twice does nothing more.
    ///
    /// An embedder that stops its own worker does not wait. It must not wait for another thread that stops the worker
    /// either: the two would wait for each other forever.
    fn stop<'py>(&self, py: Python<'py>) -> Returned<'py> {
        py.detach(|| self.0.stop()).to_python(py)
    }

    fn __enter__(this: Py<Self>) -> Py<Self> {
        this
    }

    #[pyo3(signature = (*_exception))]
    fn __exit__(&self, py: Python<'_>, _exception: &Bound<'_, pyo3::types::PyTuple>) {
        py.detach(|| self.0.stop());
    }
}

impl Drop for EmbeddingWorker {
    fn drop(&mut self) {
        // Python drops it, so this thread is attached.
        Python::attach(|py| py.detach(|| self.0.stop()));
    }
}
