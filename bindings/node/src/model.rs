//! Models of the caller as JavaScript objects and functions.
//!
//! The library waits for them, and they need the event loop, so a call that uses one runs on a thread of its own. A
//! thread of the pool would be missing where the model does its own work, for example a request.

use std::sync::mpsc;
use std::thread;

use memoryd::ModelError;
use napi::bindgen_prelude::{
    FnArgs, FromNapiValue, Function, JsObjectValue, JsValuesTupleIntoVec, Object, PromiseRaw,
    ToNapiValue, Unknown,
};
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi::{Env, JsValue, Status};

use crate::error::thrown;
use crate::value::{Attempt, Vector};

/// Called from another thread than that of the event loop. A `WEAK` one does not keep the process running.
type Callback<A, const WEAK: bool = false> =
    ThreadsafeFunction<A, Unknown<'static>, A, Status, false, WEAK>;

pub struct JsEmbedder<const WEAK: bool> {
    model: String,
    min_similarity: Option<f64>,
    embed_passages: Callback<Vec<String>, WEAK>,
    embed_query: Callback<String, WEAK>,
}

impl<const WEAK: bool> JsEmbedder<WEAK> {
    pub fn new(embedder: &Object) -> napi::Result<Self> {
        Ok(Self {
            model: embedder.get_named_property("model")?,
            min_similarity: embedder.get_named_property("minSimilarity")?,
            embed_passages: method(embedder, "embedPassages")?,
            embed_query: method(embedder, "embedQuery")?,
        })
    }
}

fn method<A: JsValuesTupleIntoVec + 'static, const WEAK: bool>(
    object: &Object,
    name: &str,
) -> napi::Result<Callback<A, WEAK>> {
    let function: Function<A, Unknown<'static>> = object.get_named_property(name)?;
    callback(&function.bind(*object)?)
}

fn callback<A: JsValuesTupleIntoVec + 'static, const WEAK: bool>(
    function: &Function<A, Unknown<'static>>,
) -> napi::Result<Callback<A, WEAK>> {
    function.build_threadsafe_function().weak::<WEAK>().build()
}

impl<const WEAK: bool> memoryd::Embedder for JsEmbedder<WEAK> {
    fn model(&self) -> &str {
        &self.model
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        let vectors: Vec<Vector> = call(&self.embed_passages, texts.to_vec())?;
        Ok(vectors.into_iter().map(|vector| vector.0).collect())
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        let vector: Vector = call(&self.embed_query, text.to_owned())?;
        Ok(vector.0)
    }

    fn min_similarity(&self) -> Option<f64> {
        self.min_similarity
    }
}

pub type RerankArguments = FnArgs<(String, Vec<String>)>;

pub struct JsReranker(Callback<RerankArguments>);

impl JsReranker {
    pub fn new(function: &Function<RerankArguments, Unknown<'static>>) -> napi::Result<Self> {
        callback(function).map(Self)
    }
}

impl memoryd::Reranker for JsReranker {
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        call(&self.0, (query.to_owned(), passages.to_vec()).into())
    }
}

/// Calls a function and waits for what it returns, or for what its promise becomes.
fn call<A, R, const WEAK: bool>(function: &Callback<A, WEAK>, arguments: A) -> Result<R, ModelError>
where
    A: JsValuesTupleIntoVec + 'static,
    R: FromNapiValue + Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    // When the environment shuts down the call is dropped and the sender with it, so the status adds nothing.
    function.call_with_return_value(
        arguments,
        ThreadsafeFunctionCallMode::NonBlocking,
        move |returned, env| {
            if let Err(thrown) = returned.and_then(|value| settle(&env, value, sender.clone())) {
                // Nobody is waiting any more when the environment is shutting down.
                let _ = sender.send(Err(thrown));
            }
            Ok(())
        },
    );
    match receiver.recv() {
        Ok(Ok(Attempt(Ok(result)))) => Ok(result),
        Ok(Ok(Attempt(Err(error)))) => {
            Err(format!("it returned something else than expected: {error}").into())
        }
        // What the function threw. It reaches the caller unchanged.
        Ok(Err(thrown)) => Err(Box::new(thrown)),
        Err(_) => Err("the function is gone".into()),
    }
}

fn settle<R: FromNapiValue + 'static>(
    env: &Env,
    value: Unknown<'static>,
    sender: mpsc::Sender<napi::Result<Attempt<R>>>,
) -> napi::Result<()> {
    let promise = PromiseRaw::resolve(env, value)?;
    let promise: PromiseRaw<Attempt<R>> = PromiseRaw::new(env.raw(), promise.value().value);
    let failed = sender.clone();
    promise
        .then(move |context| {
            let _ = sender.send(Ok(context.value));
            Ok(())
        })?
        .catch(
            move |context: napi::bindgen_prelude::CallbackContext<Unknown>| {
                let _ = failed.send(Err(context.value.into()));
                Ok(())
            },
        )?;
    Ok(())
}

/// Runs work on a thread of its own and returns a promise of the result.
pub fn promise_from_thread<'env, T: Send + ToNapiValue + 'static>(
    env: &'env Env,
    work: impl FnOnce() -> memoryd::Result<T> + Send + 'static,
) -> napi::Result<Object<'env>> {
    let (deferred, promise) = env.create_deferred()?;
    thread::Builder::new().spawn(move || {
        let outcome = work();
        deferred.resolve(move |env: Env| outcome.map_err(|error| thrown(error, &env)));
    })?;
    Ok(promise)
}
