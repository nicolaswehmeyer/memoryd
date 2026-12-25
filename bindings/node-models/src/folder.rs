use memoryd_models::{Model, ModelFolder};
use napi::Env;
use napi::bindgen_prelude::Object;
use napi_derive::napi;

use crate::call::promise;
use crate::error::Error;
use crate::types::{ModelInfo, model, model_or_default};

/// Every model this package knows.
#[napi]
pub fn models() -> Vec<ModelInfo> {
    Model::ALL.into_iter().map(Into::into).collect()
}

/// Downloads what is missing of a model from huggingface.co and compares the checksums. Without `name` it is `'compact'`,
/// 164 MB, which knows a hundred languages. `folder` is that of
/// `Options.folder` and is created if needed. Nothing else in this package uses the network, and nothing downloads by
/// itself.
///
/// Fails with `FILE` when a file cannot be fetched, is not the expected one, or cannot be written. What was complete
/// before stays.
#[napi(ts_return_type = "Promise<void>")]
pub fn download<'env>(
    env: &'env Env,
    #[napi(ts_arg_type = "Model")] name: Option<String>,
    folder: Option<String>,
) -> napi::Result<Object<'env>> {
    promise(env, move || {
        let name = model_or_default(name)?;
        Ok(folder_or_default(folder)?.download(name)?)
    })
}

/// Whether every file of a model is there in its full size. The checksum was compared before a file got its name.
#[napi(ts_return_type = "Promise<boolean>")]
pub fn has<'env>(
    env: &'env Env,
    #[napi(ts_arg_type = "Model")] name: String,
    folder: Option<String>,
) -> napi::Result<Object<'env>> {
    promise(env, move || {
        let name = model(&name)?;
        Ok(folder_or_default(folder)?.has(name))
    })
}

pub fn folder_or_default(folder: Option<String>) -> Result<ModelFolder, Error> {
    Ok(match folder {
        Some(path) => ModelFolder::new(path),
        None => ModelFolder::of_user()?,
    })
}
