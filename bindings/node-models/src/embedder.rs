use std::sync::Arc;

use napi::Env;
use napi::bindgen_prelude::{Float32Array, Object};
use napi_derive::napi;

use crate::call::promise;
use crate::error::{Error, thrown};
use crate::folder::folder_or_default;
use crate::types::{Options, Recipe, Settings, model_or_default};

/// A model that turns text into vectors, as `embedPending` and `EmbeddingWorker` of the package `memoryd` take it.
///
/// Loads on first use, so making one costs nothing and the first call takes longer. The work is done outside the event
/// loop. Calls run side by side, each with up to `Settings.threads` threads.
#[napi]
pub struct LocalEmbedder {
    embedder: Arc<memoryd_models::LocalEmbedder>,
}

#[napi]
impl LocalEmbedder {
    /// One of the known models; without `name` it is `'compact'`, which knows a hundred languages.
    ///
    /// Fails with `MISSING` when its files are not in the folder, see `download`, and with `WRONG_KIND` for a reranker.
    #[napi(constructor)]
    pub fn new(
        env: Env,
        #[napi(ts_arg_type = "Model")] name: Option<String>,
        options: Option<Options>,
    ) -> napi::Result<Self> {
        let open = || {
            let (folder, settings) = options.unwrap_or_default().split();
            let (name, settings) = (model_or_default(name)?, settings.try_into()?);
            let folder = folder_or_default(folder)?;
            Ok(memoryd_models::LocalEmbedder::new(&folder, name, settings)?)
        };
        open()
            .map(Self::from)
            .map_err(|error: Error| thrown(&error, &env))
    }

    /// A model of your own: a folder with `model.onnx`, which takes `input_ids`, `attention_mask` and optionally
    /// `token_type_ids`, and the `tokenizer.json` that belongs to it. The files are read on first use.
    #[napi(factory)]
    pub fn from_files(
        env: Env,
        folder: String,
        recipe: Recipe,
        settings: Option<Settings>,
    ) -> napi::Result<Self> {
        let open = || {
            let (recipe, settings) = (recipe.try_into()?, settings.unwrap_or_default().try_into()?);
            Ok(memoryd_models::LocalEmbedder::from_files(
                folder, recipe, settings,
            ))
        };
        open()
            .map(Self::from)
            .map_err(|error: Error| thrown(&error, &env))
    }

    /// Its name, which a store records with the vectors.
    #[napi(getter)]
    pub fn model(&self) -> String {
        self.embedder.recipe().id.to_string()
    }

    /// The cosine similarity that questions about something else stay below in 95 of 100 cases; `null` if nobody has
    /// measured it.
    #[napi(getter)]
    pub fn min_similarity(&self) -> Option<f64> {
        self.embedder.recipe().min_similarity
    }

    /// A vector for each passage, in the same order. Fails with `FILE` when a file of the model cannot be read or is
    /// not the one that was downloaded, and with `RUNTIME` when the model cannot be loaded or run.
    #[napi(ts_return_type = "Promise<Array<Float32Array>>")]
    pub fn embed_passages<'env>(
        &self,
        env: &'env Env,
        texts: Vec<String>,
    ) -> napi::Result<Object<'env>> {
        let embedder = Arc::clone(&self.embedder);
        promise(env, move || {
            let vectors = embedder.embed_passages(&texts)?.into_iter();
            Ok(vectors.map(Float32Array::new).collect::<Vec<_>>())
        })
    }

    /// The vector of a question. Fails like `embedPassages`.
    #[napi(ts_return_type = "Promise<Float32Array>")]
    pub fn embed_query<'env>(&self, env: &'env Env, text: String) -> napi::Result<Object<'env>> {
        let embedder = Arc::clone(&self.embedder);
        promise(env, move || {
            Ok(Float32Array::new(embedder.embed_query(&text)?))
        })
    }

    /// Whether the model is in memory. False while it is being loaded.
    #[napi]
    pub fn is_loaded(&self) -> bool {
        self.embedder.is_loaded()
    }

    /// Lets go of the model now instead of after `Settings.idle`. The next call loads it again.
    #[napi(ts_return_type = "Promise<void>")]
    pub fn unload<'env>(&self, env: &'env Env) -> napi::Result<Object<'env>> {
        let embedder = Arc::clone(&self.embedder);
        promise(env, move || {
            embedder.unload();
            Ok(())
        })
    }
}

impl From<memoryd_models::LocalEmbedder> for LocalEmbedder {
    fn from(embedder: memoryd_models::LocalEmbedder) -> Self {
        Self {
            embedder: Arc::new(embedder),
        }
    }
}
