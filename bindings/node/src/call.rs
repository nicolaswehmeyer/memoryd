//! Running library calls on the thread pool of Node.js or on the calling thread.

use std::marker::PhantomData;

use napi::bindgen_prelude::{AsyncTask, ToNapiValue, TypeName};
use napi::{Env, Task};

use crate::error::thrown;

type Work<T> = Box<dyn FnOnce() -> memoryd::Result<T> + Send>;

pub type Promised<T> = AsyncTask<Call<T>>;

pub struct Call<T> {
    work: Option<Work<T>>,
    value: PhantomData<T>,
}

impl<T: Send + ToNapiValue + TypeName + 'static> Task for Call<T> {
    // A failure becomes a JavaScript object, which only the JavaScript thread can create. So `compute` always succeeds.
    type Output = memoryd::Result<T>;
    type JsValue = T;

    fn compute(&mut self) -> napi::Result<Self::Output> {
        let work = self
            .work
            .take()
            .ok_or_else(|| napi::Error::from_reason("the call has already run"))?;
        Ok(work())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> napi::Result<T> {
        output.map_err(|error| thrown(error, &env))
    }
}

pub fn promise<T: Send + ToNapiValue + TypeName + 'static>(
    work: impl FnOnce() -> memoryd::Result<T> + Send + 'static,
) -> Promised<T> {
    AsyncTask::new(Call {
        work: Some(Box::new(work)),
        value: PhantomData,
    })
}

pub fn now<T>(env: &Env, work: impl FnOnce() -> memoryd::Result<T>) -> napi::Result<T> {
    work().map_err(|error| thrown(error, env))
}
