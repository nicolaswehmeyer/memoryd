//! Something large that is loaded when it is needed and let go when nobody has needed it for a while.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) struct Slot<T> {
    shared: Arc<Shared<T>>,
    idle: Option<Duration>,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    /// Whether there is a value. Apart from the state, so that asking does not wait for a load. Changed under its lock.
    is_loaded: AtomicBool,
    /// Told when the slot goes, so that the watching thread ends with it.
    changed: Condvar,
}

struct State<T> {
    value: Option<Arc<T>>,
    /// How many are using it.
    users: usize,
    last_used: Instant,
    is_watched: bool,
    is_gone: bool,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, state: &mut State<T>, value: Option<Arc<T>>) -> Option<Arc<T>> {
        self.is_loaded.store(value.is_some(), Ordering::Relaxed);
        std::mem::replace(&mut state.value, value)
    }
}

/// The value while it is used, which keeps it loaded.
pub(crate) struct Lease<'a, T> {
    shared: &'a Shared<T>,
    value: Arc<T>,
}

impl<T> Deref for Lease<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> Drop for Lease<'_, T> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.users -= 1;
        state.last_used = Instant::now();
    }
}

impl<T: Send + Sync + 'static> Slot<T> {
    /// `idle`: how long the value stays after its last use; forever if `None`.
    pub(crate) fn new(idle: Option<Duration>) -> Self {
        let state = State {
            value: None,
            users: 0,
            last_used: Instant::now(),
            is_watched: false,
            is_gone: false,
        };
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                is_loaded: AtomicBool::new(false),
                changed: Condvar::new(),
            }),
            idle,
        }
    }

    /// The value, loaded if it is not there. Whoever comes while it is being loaded waits for it.
    pub(crate) fn get<E>(&self, load: impl FnOnce() -> Result<T, E>) -> Result<Lease<'_, T>, E> {
        let mut state = self.shared.lock();
        let value = match &state.value {
            Some(value) => Arc::clone(value),
            None => {
                let value = Arc::new(load()?);
                self.shared.put(&mut state, Some(Arc::clone(&value)));
                value
            }
        };
        state.users += 1;
        if let Some(idle) = self.idle
            && !state.is_watched
        {
            let shared = Arc::clone(&self.shared);
            let watcher = thread::Builder::new().name("memoryd-models".to_owned());
            // Without a thread the value stays, which costs memory and nothing else.
            state.is_watched = watcher.spawn(move || watch(&shared, idle)).is_ok();
        }
        drop(state);
        Ok(Lease {
            shared: &self.shared,
            value,
        })
    }

    /// False while it is still being loaded.
    pub(crate) fn is_loaded(&self) -> bool {
        self.shared.is_loaded.load(Ordering::Relaxed)
    }

    /// Lets go of the value now. Whoever is using it keeps it until they are done.
    pub(crate) fn unload(&self) {
        let value = self.shared.put(&mut self.shared.lock(), None);
        drop(value);
    }
}

impl<T> Drop for Slot<T> {
    fn drop(&mut self) {
        self.shared.lock().is_gone = true;
        self.shared.changed.notify_all();
    }
}

/// Runs until the value is gone, by itself or because its time is over.
fn watch<T>(shared: &Shared<T>, idle: Duration) {
    let mut state = shared.lock();
    let unused = loop {
        if state.is_gone || state.value.is_none() {
            break None;
        }
        let left = if state.users > 0 {
            idle
        } else {
            idle.saturating_sub(state.last_used.elapsed())
        };
        if left.is_zero() {
            break shared.put(&mut state, None);
        }
        let waited = shared.changed.wait_timeout(state, left);
        state = waited.unwrap_or_else(PoisonError::into_inner).0;
    };
    state.is_watched = false;
    drop(state);
    // Without the lock, because freeing it takes a while.
    drop(unused);
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    const SHORT: Duration = Duration::from_millis(30);

    fn wait_until(is_done: impl Fn() -> bool) {
        let start = Instant::now();
        while !is_done() {
            assert!(start.elapsed() < Duration::from_secs(20));
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn it_is_loaded_once_and_again_after_it_was_let_go() {
        let loads = AtomicUsize::new(0);
        let slot = Slot::new(Some(SHORT));
        let get = || slot.get(|| Ok::<_, Infallible>(loads.fetch_add(1, Ordering::Relaxed)));
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| assert_eq!(*get().unwrap(), 0));
            }
        });
        for expected in 1..3 {
            wait_until(|| !slot.is_loaded());
            assert_eq!(*get().unwrap(), expected);
        }
    }

    #[test]
    fn it_stays_while_it_is_used() {
        let slot = Slot::new(Some(SHORT));
        let lease = slot.get(|| Ok::<_, Infallible>(())).unwrap();
        // Asked again and again, also while the thread that watches holds the lock.
        let start = Instant::now();
        while start.elapsed() < SHORT * 4 {
            assert!(slot.is_loaded());
        }
        drop(lease);
        wait_until(|| !slot.is_loaded());
    }

    #[test]
    fn it_can_stay_forever_or_go_at_once() {
        let slot = Slot::new(None);
        drop(slot.get(|| Ok::<_, Infallible>(vec![1])).unwrap());
        thread::sleep(SHORT);
        assert!(slot.is_loaded());
        let lease = slot.get(|| Ok::<_, Infallible>(vec![2])).unwrap();
        slot.unload();
        assert!(!slot.is_loaded());
        assert_eq!(*lease, [1]);
        drop(lease);
        assert!(slot.get(|| Err::<Vec<i32>, _>("broken")).is_err());
        assert!(!slot.is_loaded());
    }

    /// The thread that watches ends with the slot and does not keep the value.
    #[test]
    fn nothing_is_left_behind() {
        let slot = Slot::new(Some(Duration::from_secs(3600)));
        let lease = slot.get(|| Ok::<_, Infallible>(())).unwrap();
        let value = Arc::downgrade(&lease.value);
        drop(lease);
        drop(slot);
        wait_until(|| value.upgrade().is_none());
    }
}
