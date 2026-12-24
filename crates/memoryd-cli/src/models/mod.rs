//! Search by meaning and a better order, with models that run on this machine.
//!
//! A store without vectors is searched by words. `memoryd embed` gives it vectors, and from then on every command and the
//! MCP server use the same model for new text and for questions.

mod catalog;
mod folder;
mod runner;

use std::sync::OnceLock;

use clap::{Args, Subcommand};
use memoryd::{Embedder, Error, Hit, Query, Store};
use serde::Serialize;

use catalog::Model;
use folder::Folder;
use runner::{LocalEmbedder, LocalReranker};

use crate::failure::{Failure, warn};
use crate::output::Output;
use crate::store::Location;

/// The passages a reranker reads. Looking further down finds more and takes longer in proportion.
const RERANK_DEPTH: usize = 50;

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
    pub fn search(
        &self,
        store: &Store,
        mut query: Query,
        rerank: bool,
    ) -> memoryd::Result<Vec<Hit>> {
        if let Some(name) = store.vector_model()?
            && let Some(embedder) = self.embedder_of(&name)?
            && !query.text.trim().is_empty()
        {
            let vector = embedder.embed_query(&query.text).map_err(Error::Model)?;
            query = query.vector(vector);
        }
        if rerank {
            store.search_reranked(query, self.reranker()?, RERANK_DEPTH)
        } else {
            store.search(query)
        }
    }

    /// Gives new passages vectors if the store has some. `before` is its model from before the write, because a store
    /// forgets it with the last vector. The text is stored either way, so a failure is only reported.
    pub fn keep_up(&self, store: &Store, before: Option<&str>) {
        let Some(name) = before else { return };
        let embedded = self.embedder_of(name).and_then(|embedder| match embedder {
            Some(embedder) => embed(store, embedder),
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
        if !self.folder.has(model) {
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
        let embedding = model
            .embedding()
            .ok_or_else(|| Error::Model(format!("{} makes no vectors", model.name()).into()))?;
        let folder = self.folder(model)?;
        let loaded = LocalEmbedder::load(&folder, embedding).map_err(Error::Model)?;
        Ok(self.embedder.get_or_init(|| loaded))
    }

    fn reranker(&self) -> memoryd::Result<&LocalReranker> {
        if let Some(loaded) = self.reranker.get() {
            return Ok(loaded);
        }
        let folder = self.folder(Model::Reranker)?;
        let loaded = LocalReranker::load(&folder).map_err(Error::Model)?;
        Ok(self.reranker.get_or_init(|| loaded))
    }

    fn folder(&self, model: Model) -> memoryd::Result<std::path::PathBuf> {
        if !self.folder.has(model) {
            return Err(Error::Model(missing(model, "it is needed for this").into()));
        }
        let failed = |_| Error::Model("no folder for models".into());
        self.folder.of(model).map_err(failed)
    }
}

fn missing(model: Model, consequence: &str) -> String {
    let name = model.name();
    format!(
        "the model {name} is not on this machine, `memoryd models download {name}` gets it; {consequence}"
    )
}

/// Returns how many passages got a vector.
fn embed(store: &Store, embedder: &LocalEmbedder) -> memoryd::Result<usize> {
    let embedded = store.embed_pending(embedder)?;
    if embedded > 0 && store.stats()?.vector_min_similarity.is_none() {
        store.set_min_similarity(Some(embedder.min_similarity()))?;
    }
    Ok(embedded)
}

/// Search this store by meaning as well as by words
///
/// Gives every passage a vector from a small model that runs on this machine. From then on every command and the MCP
/// server do the same for new text and for questions. `memoryd models download` gets the model first.
#[derive(Args)]
pub struct Embed {
    /// Which one: english or multilingual. Without it the one the store has, or english
    #[arg(long, value_enum)]
    model: Option<Model>,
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
            let model = self.model.or(current).unwrap_or(Model::English);
            let embedder = location.models().embedder(model)?;
            let model = embedder.model().to_owned();
            if self.replace && stored.is_some_and(|stored| stored != model) {
                store.clear_vectors()?;
            }
            let embedded = embed(store, embedder)?;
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
        models: Vec<Model>,
    },
    /// Show the models, their licences and whether they are on this machine
    List,
}

#[derive(Serialize)]
struct Listed {
    name: &'static str,
    origin: &'static str,
    bytes: u64,
    downloaded: bool,
    folder: String,
}

impl Command {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        let folder = &location.models().folder;
        let list = |model: Model| -> Result<Listed, Failure> {
            Ok(Listed {
                name: model.name(),
                origin: model.origin(),
                bytes: model.files().iter().map(|file| file.bytes).sum(),
                downloaded: folder.has(model),
                folder: folder.of(model)?.display().to_string(),
            })
        };
        let models = match self {
            Self::Download { models } => {
                for model in &models {
                    folder.download(*model)?;
                }
                models
            }
            Self::List => Model::ALL.to_vec(),
        };
        let listed = models
            .into_iter()
            .map(list)
            .collect::<Result<Vec<_>, _>>()?;
        output.list(&listed, |models| models.iter().map(render).collect())
    }
}

fn render(model: &Listed) -> String {
    let place = if model.downloaded {
        model.folder.as_str()
    } else {
        "not downloaded"
    };
    let megabytes = model.bytes.div_ceil(1_000_000);
    format!(
        "{}  {megabytes} MB  {}  {place}\n",
        model.name, model.origin
    )
}
