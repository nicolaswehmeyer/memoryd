//! Vectors in the background, with a model that needs the event loop.

use std::cell::RefCell;
use std::sync::Arc;
use std::thread;

use napi::Env;
use napi::bindgen_prelude::Object;
use napi_derive::napi;

use crate::call::now;
use crate::model::{JsEmbedder, promise_from_thread};
use crate::open::Use;
use crate::store::Store;
use crate::types;
use crate::types::worker::{WorkerOptions, WorkerStatus};

/// Gives new text its vectors in the background, so that storing text never waits for a model.
///
/// Storing text only writes it. The worker notices a write of the same `Store`, and after a while those of other
/// processes, and embeds what is pending in small steps. Until then the text is found by its words. When the model
/// fails, it tries again later.
///
/// It ends with `stop` and when the store is closed. Do one of them: when nobody has the store any more the worker ends
/// after both were garbage collected, but nobody knows when that is.
///
/// It does not keep the process running. A promise that only its embedder resolves does not either; that of
/// `waitUntilIdle` and `stop` does.
#[napi]
pub struct EmbeddingWorker {
    worker: Arc<memoryd::EmbeddingWorker>,
    /// Until it has been stopped.
    running: RefCell<Option<Use>>,
}

#[napi]
impl EmbeddingWorker {
    /// Starts with what is pending now. The embedder is used as by `Store.embedPending`.
    ///
    /// Two workers on one store do some work twice and no harm. What the embedder throws is in
    /// `WorkerStatus.lastError`.
    #[napi]
    pub fn start(
        env: Env,
        store: &Store,
        #[napi(ts_arg_type = "Embedder")] embedder: Object,
        options: Option<WorkerOptions>,
    ) -> napi::Result<EmbeddingWorker> {
        let embedder = Arc::new(JsEmbedder::<true>::new(&embedder)?);
        now(&env, || {
            let options = options.unwrap_or_default().try_into()?;
            let (store, running) = store.handle().worker()?;
            Ok(Self {
                worker: Arc::new(memoryd::EmbeddingWorker::start(store, embedder, options)),
                running: RefCell::new(Some(running)),
            })
        })
    }

    /// What it has done so far.
    #[napi]
    pub fn status(&self) -> WorkerStatus {
        self.worker.status().into()
    }

    /// Waits until everything that is stored now has a vector. Becomes false after `patience`, in milliseconds, or as
    /// soon as the worker is stopped or has ended.
    #[napi(ts_return_type = "Promise<boolean>")]
    pub fn wait_until_idle<'env>(
        &self,
        env: &'env Env,
        patience: f64,
    ) -> napi::Result<Object<'env>> {
        let worker = Arc::clone(&self.worker);
        promise_from_thread(env, move || {
            Ok(worker.wait_until_idle(types::milliseconds("patience", patience)?))
        })
    }

    /// Ends the worker after the step it is in, for which this waits, and returns what it has done. Whoever waits for
    /// the worker stops waiting. Stopping twice does nothing.
    ///
    /// Inside the embedder of this worker it only asks for the end, because the step cannot wait for itself.
    #[napi(ts_return_type = "Promise<WorkerStatus>")]
    pub fn stop<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let running = self.running.take();
        let worker = Arc::clone(&self.worker);
        promise_from_thread(env, move || {
            let status = WorkerStatus::from(worker.stop());
            drop(running);
            Ok(status)
        })
    }
}

impl Drop for EmbeddingWorker {
    /// The step it is in may need the event loop, so nothing here waits for it.
    fn drop(&mut self) {
        if self.running.take().is_some() {
            let worker = Arc::clone(&self.worker);
            thread::spawn(move || worker.stop());
        }
    }
}
