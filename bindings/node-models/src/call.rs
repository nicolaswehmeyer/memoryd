//! Running a model outside the event loop.

use std::thread;

use napi::Env;
use napi::bindgen_prelude::{Object, ToNapiValue};

use crate::error::{Error, thrown};

/// Runs work on a thread of its own and returns a promise of the result. A thread of the pool would be missing for
/// files and requests all the while.
pub fn promise<'env, T: Send + ToNapiValue + 'static>(
    env: &'env Env,
    work: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> napi::Result<Object<'env>> {
    let (deferred, promise) = env.create_deferred()?;
    thread::Builder::new().spawn(move || {
        let outcome = work();
        deferred.resolve(move |env: Env| outcome.map_err(|error| thrown(&error, &env)));
    })?;
    Ok(promise)
}
