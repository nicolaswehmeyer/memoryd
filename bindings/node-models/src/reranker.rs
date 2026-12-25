use std::sync::Arc;

use napi::Env;
use napi::bindgen_prelude::Object;
use napi_derive::napi;

use crate::call::promise;
use crate::error::{Error, thrown};
use crate::folder::folder_or_default;
use crate::types::{Options, model};

/// A model that reads a question and a passage together and says how well the passage answers it.
///
/// Its `score` is a reranker for `searchReranked` of the package `memoryd`, also without the object:
/// `store.searchReranked(question, reranker.score, 20)`. Loads on first use, like `LocalEmbedder`.
#[napi]
pub struct LocalReranker {
    reranker: Arc<memoryd_models::LocalReranker>,
}

#[napi]
impl LocalReranker {
    /// One of the known models.
    ///
    /// Fails with `MISSING` when its files are not in the folder, see `download`, and with `WRONG_KIND` for a model
    /// that makes vectors.
    #[napi(constructor)]
    pub fn new(
        env: Env,
        #[napi(ts_arg_type = "Model")] name: String,
        options: Option<Options>,
    ) -> napi::Result<Self> {
        let open = || {
            let (folder, settings) = options.unwrap_or_default().split();
            let (name, settings) = (model(&name)?, settings.try_into()?);
            let folder = folder_or_default(folder)?;
            Ok(memoryd_models::LocalReranker::new(&folder, name, settings)?)
        };
        let reranker = open().map_err(|error: Error| thrown(&error, &env))?;
        Ok(Self {
            reranker: Arc::new(reranker),
        })
    }

    /// A score for each passage, in the same order; higher is better. Fails with `FILE` when a file of the model cannot
    /// be read or is not the one that was downloaded, and with `RUNTIME` when the model cannot be loaded or run.
    #[napi(ts_return_type = "Promise<Array<number>>")]
    pub fn score<'env>(
        &self,
        env: &'env Env,
        question: String,
        passages: Vec<String>,
    ) -> napi::Result<Object<'env>> {
        let reranker = Arc::clone(&self.reranker);
        promise(env, move || Ok(reranker.score(&question, &passages)?))
    }

    /// Whether the model is in memory. False while it is being loaded.
    #[napi]
    pub fn is_loaded(&self) -> bool {
        self.reranker.is_loaded()
    }

    /// Lets go of the model now instead of after `Settings.idle`. The next call loads it again.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn unload<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let reranker = Arc::clone(&self.reranker);
        promise(env, move || {
            reranker.unload();
            Ok(())
        })
    }
}
