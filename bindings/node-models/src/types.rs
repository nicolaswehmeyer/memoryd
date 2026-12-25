//! The plain data of the API as JavaScript objects.

use std::time::Duration;

use memoryd_models::{Model, Pooling};
use napi::bindgen_prelude::{Either, Null};
use napi_derive::napi;

use crate::error::Error;

/// How much of the machine a model may use. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
#[derive(Default)]
pub struct Settings {
    /// Most threads at a time, from 1 to 16. A batch is divided among them, one text for each. By default half of the
    /// processors and at most 4, so that an application stays responsive.
    pub threads: Option<f64>,
    /// How long a model stays in memory after its last use, in milliseconds. `null`: until nobody has the object any
    /// more. Five minutes by default.
    #[napi(ts_type = "number | null")]
    pub idle: Option<Either<f64, Null>>,
}

/// Where a known model is, and how much of the machine it may use.
#[napi(object, object_to_js = false)]
#[derive(Default)]
pub struct Options {
    /// The folder with the models, one folder for each. By default `memoryd/models` in the cache folder of the user,
    /// which the command line tool uses as well.
    pub folder: Option<String>,
    /// See `Settings.threads`.
    pub threads: Option<f64>,
    /// See `Settings.idle`.
    #[napi(ts_type = "number | null")]
    pub idle: Option<Either<f64, Null>>,
}

impl Options {
    pub fn split(self) -> (Option<String>, Settings) {
        let settings = Settings {
            threads: self.threads,
            idle: self.idle,
        };
        (self.folder, settings)
    }
}

impl TryFrom<Settings> for memoryd_models::Settings {
    type Error = Error;

    fn try_from(settings: Settings) -> Result<Self, Error> {
        let mut converted = Self::default();
        if let Some(threads) = settings.threads {
            let threads = whole("threads", threads)?;
            converted = converted.threads(usize::try_from(threads).unwrap_or(usize::MAX));
        }
        Ok(match settings.idle {
            None => converted,
            Some(Either::A(idle)) => {
                converted.idle(Some(Duration::from_millis(whole("idle", idle)?)))
            }
            Some(Either::B(_)) => converted.idle(None),
        })
    }
}

/// JavaScript has one number type. Truncating or wrapping a wrong one would hide the mistake.
fn whole(field: &'static str, value: f64) -> Result<u64, Error> {
    if value.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&value) {
        return Ok(value as u64);
    }
    Err(Error::InvalidInput {
        field,
        reason: format!("must be a whole number that is not negative, got {value}"),
    })
}

/// How an embedding model of your own is used.
#[napi(object, object_to_js = false)]
pub struct Recipe {
    /// What a store records with its vectors. Has to change with everything that changes the vectors.
    pub id: String,
    /// How its output becomes one vector: the first token stands for the text, or the mean of all tokens. `'mean'` is
    /// also for a model that returns a single vector.
    #[napi(ts_type = "'first' | 'mean'")]
    pub pooling: String,
    /// What the model was trained to see in front of a question; nothing by default.
    pub before_question: Option<String>,
    /// What the model was trained to see in front of a passage; nothing by default.
    pub before_passage: Option<String>,
    /// The cosine similarity that questions about something else stay below in 95 of 100 cases, if somebody has
    /// measured it. [docs/design.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/design.md) says how.
    #[napi(ts_type = "number | null")]
    pub min_similarity: Option<f64>,
}

impl TryFrom<Recipe> for memoryd_models::Recipe {
    type Error = Error;

    fn try_from(recipe: Recipe) -> Result<Self, Error> {
        let pooling = match recipe.pooling.as_str() {
            "first" => Pooling::First,
            "mean" => Pooling::Mean,
            other => {
                return Err(Error::InvalidInput {
                    field: "recipe.pooling",
                    reason: format!("{other:?} is neither \"first\" nor \"mean\""),
                });
            }
        };
        let converted = Self::new(recipe.id, pooling).prefixes(
            recipe.before_question.unwrap_or_default(),
            recipe.before_passage.unwrap_or_default(),
        );
        Ok(match recipe.min_similarity {
            Some(similarity) => converted.min_similarity(similarity),
            None => converted,
        })
    }
}

/// A model that can be downloaded.
#[napi(object, object_from_js = false)]
pub struct ModelInfo {
    /// A short name, which is also that of its folder.
    #[napi(ts_type = "Model")]
    pub name: String,
    /// Where it comes from, and its licence.
    pub origin: String,
    /// The size of its files.
    pub bytes: f64,
    /// What a store records with its vectors, as `LocalEmbedder.model`; missing for a reranker.
    pub vector_model: Option<String>,
}

impl From<Model> for ModelInfo {
    fn from(model: Model) -> Self {
        Self {
            name: model.name().to_owned(),
            origin: model.origin().to_owned(),
            bytes: model.bytes() as f64,
            vector_model: model.recipe().map(|recipe| recipe.id.into_owned()),
        }
    }
}

/// The default without a name.
pub fn model_or_default(name: Option<String>) -> Result<Model, Error> {
    name.map_or(Ok(Model::DEFAULT), |name| model(&name))
}

pub fn model(name: &str) -> Result<Model, Error> {
    Model::from_name(name).ok_or_else(|| {
        let known: Vec<_> = Model::ALL.iter().map(|model| model.name()).collect();
        Error::InvalidInput {
            field: "model",
            reason: format!("{name:?} is not one of {}", known.join(", ")),
        }
    })
}
