//! Which public calls are running, so that closing a store can wait for them.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::{Condvar, Mutex, PoisonError};

use crate::db::lock;
use crate::{Error, Result};

thread_local! {
    /// The stores this thread is inside of, by the address of their [`Calls`], which cannot move while one is running. More
    /// than one entry when a hook of the caller calls a store again.
    static INSIDE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

#[derive(Default)]
pub(crate) struct Calls {
    state: Mutex<State>,
    /// Told when the last running call ends.
    idle: Condvar,
}

#[derive(Default)]
struct State {
    running: usize,
    is_closed: bool,
}

/// A public call from its start to its end. A single step of it, such as one transaction, is not enough: a close between two
/// steps would report a call as failed that has already changed something.
pub(crate) struct Call<'a> {
    calls: &'a Calls,
    /// It has to end on the thread it began on.
    _thread: PhantomData<*const ()>,
}

impl Calls {
    /// Begins a call. After [`close`](Self::close) only calls from inside a running one begin, because that one was promised
    /// to end as if nothing had happened.
    pub(crate) fn enter(&self) -> Result<Call<'_>> {
        let is_nested = self.is_inside();
        let mut state = lock(&self.state);
        if state.is_closed && !is_nested {
            return Err(Error::Closed);
        }
        state.running += 1;
        drop(state);
        INSIDE.with_borrow_mut(|inside| inside.push(self.address()));
        Ok(Call {
            calls: self,
            _thread: PhantomData,
        })
    }

    /// Lets no new call begin and waits for the running ones.
    pub(crate) fn close(&self) -> Result<()> {
        if self.is_inside() {
            return Err(Error::CloseInCall);
        }
        let mut state = lock(&self.state);
        state.is_closed = true;
        while state.running > 0 {
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }

    fn is_inside(&self) -> bool {
        INSIDE.with_borrow(|inside| inside.contains(&self.address()))
    }

    fn address(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        INSIDE.with_borrow_mut(|inside| {
            if let Some(place) = inside
                .iter()
                .rposition(|store| *store == self.calls.address())
            {
                inside.remove(place);
            }
        });
        let mut state = lock(&self.calls.state);
        state.running -= 1;
        if state.running == 0 {
            self.calls.idle.notify_all();
        }
    }
}
