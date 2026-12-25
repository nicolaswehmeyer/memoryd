//! Search by meaning and a better order, with models that run on this machine.
//!
//! A store without vectors is searched by words. `memoryd embed` gives it vectors, and from then on every command and the
//! MCP server use the same model for new text and for questions.

use std::path::PathBuf;
use std::sync::OnceLock;

use clap::builder::PossibleValue;
use clap::{Args, Subcommand, ValueEnum};
use memoryd::{Error, Federation, Hit, Mode, Query, Store};
use memoryd_models::{LocalEmbedder, LocalReranker, Model, ModelFolder, Settings};
use serde::Serialize;

use crate::failure::{Failure, warn};
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// The passages a reranker reads. Looking further down finds more and takes longer in proportion.
const RERANK_DEPTH: usize = 50;

#[derive(Args, Clone)]
struct Folder {
    /// Folder of the downloaded models [default: the cache folder of the user]
    #[arg(
        long = "models",
        global = true,
        value_name = "DIR",
        env = "MEMORYD_MODELS",
        hide_env_values = true,
        display_order = 102
    )]
    models_folder: Option<PathBuf>,
}

impl Folder {
    fn open(&self) -> memoryd_models::Result<ModelFolder> {
        match &self.models_folder {
            Some(folder) => Ok(ModelFolder::new(folder)),
            None => ModelFolder::of_user(),
        }
    }
}

/// A model as the command line spells it.
#[derive(Clone, Copy)]
pub struct Named(Model);

impl ValueEnum for Named {
    fn value_variants<'a>() -> &'a [Self] {
        &[
            Self(Model::English),
            Self(Model::Multilingual),
            Self(Model::Compact),
            Self(Model::Static),
            Self(Model::Reranker),
        ]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        let help = match self.0 {
            Model::English => "English",
            Model::Multilingual => "Around a hundred languages, English among them; the largest",
            Model::Compact => "Around a hundred languages, with two thirds of the memory",
            Model::Static => "40 languages; hundreds of times faster, small, and finds less",
            Model::Reranker => {
                "Reads questions and passages together to improve the order; English"
            }
            _ => return None,
        };
        Some(PossibleValue::new(self.0.name()).help(help))
    }
}

/// The program has nothing else to do while a model runs. The MCP server lets go of it between two questions that are far
/// apart.
fn settings() -> Settings {
    Settings::dedicated().idle(Some(Settings::DEFAULT_IDLE))
}

fn failed(error: memoryd_models::Error) -> Error {
    Error::Model(error.into())
}

/// The models of one run of the program. Each is loaded when it is first needed.
#[derive(Args)]
pub struct Models {
    #[command(flatten)]
    folder: Folder,
    #[arg(skip)]
    embedder: OnceLock<LocalEmbedder>,
    #[arg(skip)]
    reranker: OnceLock<LocalReranker>,
}

impl Models {
    /// Gives a query the vector of its text, if the store has vectors of a model that is there.
    fn with_vector(&self, store: &Store, query: Query) -> memoryd::Result<Query> {
        if query.mode != Mode::Typeahead
            && let Some(name) = store.vector_model()?
            && let Some(embedder) = self.embedder_of(&name)?
            && !query.text.trim().is_empty()
        {
            let vector = embedder.embed_query(&query.text).map_err(failed)?;
            return Ok(query.vector(vector));
        }
        Ok(query)
    }

    pub fn search(&self, store: &Store, query: Query, rerank: bool) -> memoryd::Result<Vec<Hit>> {
        let query = self.with_vector(store, query)?;
        if rerank {
            store.search_reranked(query, self.reranker()?, RERANK_DEPTH)
        } else {
            store.search(query)
        }
    }

    /// The same over several stores. The first one says which model makes the vector.
    pub fn search_all(
        &self,
        first: &Store,
        stores: &Federation<'_>,
        query: Query,
        rerank: bool,
    ) -> memoryd::Result<Vec<Hit>> {
        let query = self.with_vector(first, query)?;
        if rerank {
            stores.search_reranked(query, self.reranker()?, RERANK_DEPTH)
        } else {
            stores.search(query)
        }
    }

    /// Gives new passages vectors if the store has some. `before` is its model from before the write, because a store
    /// forgets it with the last vector. The text is stored either way, so a failure is only reported.
    pub fn keep_up(&self, store: &Store, before: Option<&str>) {
        let Some(name) = before else { return };
        let embedded = self.embedder_of(name).and_then(|embedder| match embedder {
            Some(embedder) => store.embed_pending(embedder),
            None => Ok(0),
        });
        if let Err(error) = embedded {
            warn(&format!(
                "stored, but new text is found by words only: {error}"
            ));
        }
    }

    /// `None` when the vectors come from somewhere else, or the model was not downloaded.
    fn embedder_of(&self, name: &str) -> memoryd::Result<Option<&LocalEmbedder>> {
        let Some(model) = Model::with_vectors_of(name) else {
            return Ok(None);
        };
        if !self.folder.open().map_err(failed)?.has(model) {
            warn(&missing(
                model,
                "until then only words count and new text gets no vectors",
            ));
            return Ok(None);
        }
        self.embedder(model).map(Some)
    }

    fn embedder(&self, model: Model) -> memoryd::Result<&LocalEmbedder> {
        if let Some(loaded) = self.embedder.get() {
            return Ok(loaded);
        }
        let folder = self.folder(model)?;
        let loaded = LocalEmbedder::new(&folder, model, settings()).map_err(failed)?;
        Ok(self.embedder.get_or_init(|| loaded))
    }

    fn reranker(&self) -> memoryd::Result<&LocalReranker> {
        if let Some(loaded) = self.reranker.get() {
            return Ok(loaded);
        }
        let folder = self.folder(Model::Reranker)?;
        let loaded = LocalReranker::new(&folder, Model::Reranker, settings()).map_err(failed)?;
        Ok(self.reranker.get_or_init(|| loaded))
    }

    fn folder(&self, model: Model) -> memoryd::Result<ModelFolder> {
        let folder = self.folder.open().map_err(failed)?;
        if !folder.has(model) {
            return Err(Error::Model(missing(model, "it is needed for this").into()));
        }
        Ok(folder)
    }
}

fn missing(model: Model, consequence: &str) -> String {
    let name = model.name();
    format!(
        "the model {name} is not on this machine, `memoryd models download {name}` gets it; {consequence}"
    )
}

/// Search this store by meaning as well as by words
///
/// Gives every passage a vector from a small model that runs on this machine. From then on every command and the MCP
/// server do the same for new text and for questions. `memoryd models download` gets the model first.
#[derive(Args)]
pub struct Embed {
    /// Which one makes the vectors. Without it the one the store has, or english
    #[arg(long, value_enum)]
    model: Option<Named>,
    /// Remove vectors that come from another model first
    #[arg(long)]
    replace: bool,
}

#[derive(Serialize)]
struct Embedded {
    model: String,
    embedded: usize,
}

impl Embed {
    pub fn run(&self, location: &Location, output: Output) -> Result<(), Failure> {
        location.with(|store| {
            let stored = store.vector_model()?;
            let current = stored.as_deref().and_then(Model::with_vectors_of);
            let asked = self.model.map(|named| named.0);
            let model = asked.or(current).unwrap_or(Model::English);
            let embedder = location.models().embedder(model)?;
            let model = embedder.recipe().id.clone().into_owned();
            if self.replace && stored.is_some_and(|stored| stored != model) {
                store.clear_vectors()?;
            }
            let embedded = store.embed_pending(embedder)?;
            output.one(&Embedded { model, embedded }, |done| {
                let plural = if embedded == 1 { "" } else { "s" };
                format!("{embedded} passage{plural} embedded with {}\n", done.model)
            })
        })
    }
}

#[derive(Subcommand)]
pub enum Command {
    /// Get models from huggingface.co and compare their checksums. The only command that uses the network
    Download {
        /// Which ones
        #[arg(required = true)]
        models: Vec<Named>,
    },
    /// Show the models, their licences and whether they are on this machine
    List,
}

#[derive(Serialize)]
pub struct Listed {
    pub name: &'static str,
    pub origin: &'static str,
    pub bytes: u64,
    pub downloaded: bool,
    pub folder: String,
}

impl Command {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let stopped = |error: memoryd_models::Error| Failure::Failed(error.to_string());
        let folder = location.models().folder.open().map_err(stopped)?;
        let models = match self {
            Self::Download { models } => {
                for Named(model) in &models {
                    folder.download(*model).map_err(stopped)?;
                }
                models.into_iter().map(|named| named.0).collect()
            }
            Self::List => Model::ALL.to_vec(),
        };
        let list = |model: Model| Listed {
            name: model.name(),
            origin: model.origin(),
            bytes: model.bytes(),
            downloaded: folder.has(model),
            folder: folder.path_of(model).display().to_string(),
        };
        let listed: Vec<Listed> = models.into_iter().map(list).collect();
        output.list(&listed, render::models)
    }
}
