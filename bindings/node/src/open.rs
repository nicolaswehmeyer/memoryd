//! An open store and the calls that use it.

use std::convert::Infallible;
use std::ops::Deref;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use memoryd::{Error, Result, Store};

/// A store as everything that uses it shares it, so that closing it counts for all of them.
#[derive(Clone)]
pub struct Handle(Arc<Mutex<Option<Open>>>);

impl Handle {
    pub fn new(store: Store) -> Self {
        Self(Arc::new(Mutex::new(Some(Open::new(store)))))
    }

    /// Fails when the store was closed.
    pub fn call(&self) -> Result<Call> {
        self.lock().as_ref().map(Open::call).ok_or(Error::Closed)
    }

    /// The store for a worker, which `close` does not wait for. Fails when it was closed.
    pub fn worker(&self) -> Result<(Arc<Store>, Use)> {
        let open = self.lock();
        open.as_ref()
            .map(|open| (Arc::clone(&open.store), Use(Arc::clone(&open.uses))))
            .ok_or(Error::Closed)
    }

    /// Whether neither a call nor a worker uses the store.
    pub fn is_idle(&self) -> bool {
        let open = self.lock();
        open.as_ref()
            .is_none_or(|open| Arc::strong_count(&open.uses) == 1)
    }

    /// Refuses every other call from now on. `None` when that has happened before.
    pub fn take(&self) -> Option<Open> {
        self.lock().take()
    }

    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Counts as a use of the store as long as it exists.
pub struct Use(#[expect(dead_code, reason = "only counted")] Arc<()>);

/// The library waits for the calls that have begun. One that was made and still waits for a thread of Node.js has not,
/// and would be refused, so this lets all of them end first.
pub struct Open {
    store: Arc<Store>,
    uses: Arc<()>,
    calls: Sender<Infallible>,
    ended: Receiver<Infallible>,
}

/// The use of a store by one call, from the time it is made.
pub struct Call {
    store: Arc<Store>,
    _use: Use,
    _running: Sender<Infallible>,
}

impl Deref for Call {
    type Target = Store;

    fn deref(&self) -> &Store {
        &self.store
    }
}

impl Open {
    fn new(store: Store) -> Self {
        let (calls, ended) = channel();
        Self {
            store: Arc::new(store),
            uses: Arc::default(),
            calls,
            ended,
        }
    }

    fn call(&self) -> Call {
        Call {
            store: Arc::clone(&self.store),
            _use: Use(Arc::clone(&self.uses)),
            _running: self.calls.clone(),
        }
    }

    /// Lets the calls that were made before end, then closes the store.
    pub fn close(self) -> Result<()> {
        drop(self.calls);
        // Nothing is ever sent. This returns when the last call has dropped its sender.
        let _ = self.ended.recv();
        self.store.close()
    }
}
