//! Running library calls on the thread pool of Node.js or on the calling thread.

use std::marker::PhantomData;

use napi::bindgen_prelude::{AsyncTask, ToNapiValue, TypeName};
use napi::{Env, Task};

use crate::error::Failure;

type Work<T> = Box<dyn FnOnce() -> Result<T, Failure> + Send>;

pub type Promised<T> = AsyncTask<Call<T>>;

pub struct Call<T> {
    work: Option<Work<T>>,
    value: PhantomData<T>,
}

impl<T: Send + ToNapiValue + TypeName + 'static> Task for Call<T> {
    // A failure becomes a JavaScript object, which only the JavaScript thread can create. So `compute` always succeeds.
    type Output = Result<T, Failure>;
    type JsValue = T;

    fn compute(&mut self) -> napi::Result<Self::Output> {
        let work = self
            .work
            .take()
            .ok_or_else(|| napi::Error::from_reason("the call has already run"))?;
        Ok(work())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> napi::Result<T> {
        output.map_err(|failure| failure.into_thrown(&env))
    }
}

pub fn promise<T: Send + ToNapiValue + TypeName + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Promised<T> {
    AsyncTask::new(Call {
        work: Some(Box::new(work)),
        value: PhantomData,
    })
}

pub fn now<T>(env: &Env, work: impl FnOnce() -> Result<T, Failure>) -> napi::Result<T> {
    work().map_err(|failure| failure.into_thrown(env))
}
