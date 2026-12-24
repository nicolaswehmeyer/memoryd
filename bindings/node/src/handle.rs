//! Sharing a store between the calls that use it and closing it after the last of them.

use std::ops::Deref;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use memoryd::Store;

pub struct Handle {
    store: Arc<Store>,
    finished: Arc<Finished>,
}

#[derive(Default)]
struct Finished {
    lock: Mutex<()>,
    signal: Condvar,
}

/// The use of a store by one call.
pub struct Running {
    // Dropped in this order, so that the store is released before anybody is told.
    store: Arc<Store>,
    _announce: Announce,
}

struct Announce(Arc<Finished>);

impl Drop for Announce {
    fn drop(&mut self) {
        // A closing thread that has just seen this call running has to be waiting before it is woken.
        let _lock = self.0.lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.0.signal.notify_all();
    }
}

impl Deref for Running {
    type Target = Store;

    fn deref(&self) -> &Store {
        &self.store
    }
}

impl Handle {
    pub fn new(store: Store) -> Self {
        Self {
            store: Arc::new(store),
            finished: Arc::default(),
        }
    }

    pub fn running(&self) -> Running {
        Running {
            store: Arc::clone(&self.store),
            _announce: Announce(Arc::clone(&self.finished)),
        }
    }

    pub fn is_idle(&self) -> bool {
        Arc::strong_count(&self.store) == 1
    }

    /// Waits for the calls that are still running, then closes the store.
    pub fn close(self) -> memoryd::Result<()> {
        let Self {
            mut store,
            finished,
        } = self;
        let mut lock = finished.lock.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            store = match Arc::try_unwrap(store) {
                Ok(store) => return store.close(),
                Err(shared) => shared,
            };
            lock = finished
                .signal
                .wait(lock)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}
