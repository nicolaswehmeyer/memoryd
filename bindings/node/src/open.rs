//! An open store and the calls that use it.

use std::convert::Infallible;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use memoryd::{Result, Store};

/// The library waits for the step of a call that is at work, and a call can have several, with a model or a hook of the
/// caller in between. It cannot know of calls that wait for a thread of Node.js either. So this waits for whole calls.
pub struct Open {
    store: Arc<Store>,
    calls: Sender<Infallible>,
    ended: Receiver<Infallible>,
}

/// The use of a store by one call, from the time it is made.
pub struct Call {
    store: Arc<Store>,
    _running: Sender<Infallible>,
}

impl Deref for Call {
    type Target = Store;

    fn deref(&self) -> &Store {
        &self.store
    }
}

impl Open {
    pub fn new(store: Store) -> Self {
        let (calls, ended) = channel();
        Self {
            store: Arc::new(store),
            calls,
            ended,
        }
    }

    pub fn call(&self) -> Call {
        Call {
            store: Arc::clone(&self.store),
            _running: self.calls.clone(),
        }
    }

    pub fn is_idle(&self) -> bool {
        Arc::strong_count(&self.store) == 1
    }

    /// Lets the calls that were made before end, then closes the store.
    pub fn close(self) -> Result<()> {
        drop(self.calls);
        // Nothing is ever sent. This returns when the last call has dropped its sender.
        let _ = self.ended.recv();
        self.store.close()
    }
}
