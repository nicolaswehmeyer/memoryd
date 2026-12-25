//! Search by meaning and a better order, with models that run on this machine.
//!
//! The model is chosen once, by downloading it: from then on every store that gets text gets vectors too. Without one, and in
//! a store without vectors, words alone are searched. Nothing is downloaded unasked.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use clap::builder::PossibleValue;
use clap::{Args, Subcommand, ValueEnum};
use memoryd::{
    Embedder, EmbeddingWorker, Error, Federation, Hit, Mode, ModelError, Options, Query, Store,
    WorkerOptions,
};
use memoryd_models::{LocalEmbedder, LocalReranker, Model, ModelFolder, Settings};
use serde::Serialize;

use crate::failure::{Failure, warn};
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// For several languages, the best first. A model for English alone has to be asked for.
const AUTOMATIC: [Model; 3] = [Model::DEFAULT, Model::Multilingual, Model::Static];
/// Passages of a store without vectors for which a command makes them on its own. More take a while, so that is left to
/// `memoryd embed`, or to the server, which does it beside its work.
const FEW: u64 = 2_000;

/// The passages a reranker reads. Looking further down finds more and takes longer in proportion.
const RERANK_DEPTH: usize = 50;

/// What a store was before something was written to it.
pub enum Before {
    /// It had vectors of this model.
    Embedded(String),
    /// It had this many passages and no vectors.
    Words(u64),
}

impl Before {
    pub fn of(store: &Store) -> memoryd::Result<Self> {
        Ok(match store.vector_model()? {
            Some(model) => Self::Embedded(model),
            None => Self::Words(store.stats()?.passages),
        })
    }
}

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
            Model::Compact => "Around a hundred languages, from a newer and smaller network",
            Model::Static => "40 languages; many times faster, small, and finds less",
            Model::Reranker => {
                "Reads questions and passages together to improve the order; English"
            }
            _ => return None,
        };
        Some(PossibleValue::new(self.0.name()).help(help))
    }
}

fn failed(error: memoryd_models::Error) -> Error {
    Error::Model(error.into())
}

/// The models of one run of the program. Each is loaded when it is first needed.
#[derive(Args)]
pub struct Models {
    #[command(flatten)]
    folder: Folder,
    /// Hints are part of the text that gets a vector. Whoever writes to the store has to set it alike
    #[arg(
        long,
        global = true,
        env = "MEMORYD_EMBED_HINTS",
        hide_env_values = true,
        value_parser = clap::builder::FalseyValueParser::new(),
        display_order = 104
    )]
    embed_hints: bool,
    /// Give a store without vectors none, though there is a model on this machine
    #[arg(
        long,
        global = true,
        env = "MEMORYD_WORDS_ONLY",
        hide_env_values = true,
        value_parser = clap::builder::FalseyValueParser::new(),
        display_order = 105
    )]
    words_only: bool,
    /// How long a model stays loaded that nobody needs. Forever if `None`.
    #[arg(skip = Some(Settings::DEFAULT_IDLE))]
    idle: Option<Duration>,
    /// With the model it is, because another process can give the store vectors of another one.
    #[arg(skip)]
    embedder: Mutex<Option<(Model, Arc<LocalEmbedder>)>>,
    #[arg(skip)]
    reranker: OnceLock<LocalReranker>,
    #[arg(skip)]
    background: Mutex<Option<(String, EmbeddingWorker)>>,
}

/// What only the server lets its user choose.
#[derive(Args)]
pub struct ServerSettings {
    /// Let a model read the best passages of every search and put them in order; slower. `memoryd models download
    /// reranker` gets it first
    #[arg(long)]
    pub rerank: bool,
    /// Minutes after which a model leaves the memory that nobody has needed, or never
    #[arg(long, value_name = "MINUTES", value_parser = idle, default_value = "5")]
    model_idle: Idle,
}

#[derive(Clone, Copy)]
struct Idle(Option<Duration>);

fn idle(text: &str) -> Result<Idle, String> {
    if text == "never" {
        return Ok(Idle(None));
    }
    let minutes: Option<f64> = text.parse().ok();
    minutes
        .and_then(|minutes| Duration::try_from_secs_f64(minutes * 60.0).ok())
        .map(|idle| Idle(Some(idle)))
        .ok_or_else(|| format!("{text:?} is neither a number of minutes nor never"))
}

/// Makes vectors as long as the store has those of its model. Another process may take them all away to put those of another
/// model in their place, and must not find old ones there again.
struct Faithful {
    store: Weak<Store>,
    embedder: Arc<LocalEmbedder>,
}

impl Faithful {
    fn check(&self) -> Result<(), ModelError> {
        let store = self.store.upgrade().ok_or("the store is closed")?;
        match store.vector_model()? {
            None => Ok(()),
            Some(model) if model == self.embedder.recipe().id => Ok(()),
            Some(_) => Err("the store has no vectors of this model any more".into()),
        }
    }
}

impl Embedder for Faithful {
    fn model(&self) -> &str {
        &self.embedder.recipe().id
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.check()?;
        let vectors = self.embedder.embed_passages(texts)?;
        self.check()?;
        Ok(vectors)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        Ok(self.embedder.embed_query(text)?)
    }

    fn min_similarity(&self) -> Option<f64> {
        self.embedder.recipe().min_similarity
    }
}

impl Models {
    pub fn options(&self) -> Options {
        Options::default().embed_hints(self.embed_hints)
    }

    pub fn for_server(self, settings: &ServerSettings) -> Self {
        Self {
            idle: settings.model_idle.0,
            ..self
        }
    }

    /// The program has nothing else to do while a model runs.
    fn settings(&self) -> Settings {
        Settings::dedicated().idle(self.idle)
    }

    /// Gives text its vectors in the background from now on, also what other processes store, if the store has vectors of a
    /// model that is there. Has to be called again after a write, because the store may have got them since.
    pub fn follow(&self, store: &Arc<Store>) {
        let started = self.model_for(store).and_then(|name| {
            let mut background = lock(&self.background);
            if background.as_ref().map(|(name, _)| name) == name.as_ref() {
                return Ok(());
            }
            // Its model is not that of the store any more.
            *background = None;
            if let Some(name) = name
                && let Some(embedder) = self.embedder_of(&name)?
            {
                let embedder = Arc::new(Faithful {
                    store: Arc::downgrade(store),
                    embedder,
                });
                let options = WorkerOptions::default();
                let worker = EmbeddingWorker::start(Arc::clone(store), embedder, options);
                *background = Some((name, worker));
            }
            Ok(())
        });
        if let Err(error) = started {
            warn(&format!("new text is found by words only: {error}"));
        }
    }

    /// Lets the background come to an end, so that what was stored last has its vectors too.
    pub fn finish(&self) {
        const PATIENCE: Duration = Duration::from_secs(30);
        if let Some((_, worker)) = lock(&self.background).take() {
            worker.wait_until_idle(PATIENCE);
            if let Some(error) = worker.stop().last_error {
                warn(&format!("some text is found by words only: {error}"));
            }
        }
    }

    /// Gives a query the vector of its text, if the store has vectors of a model that is there.
    fn with_vector(&self, store: &Store, query: Query) -> memoryd::Result<Query> {
        let mut query = query;
        if query.mode != Mode::Typeahead
            && let Some(name) = store.vector_model()?
            && let Some(embedder) = self.embedder_of(&name)?
        {
            let vector = |text: &str| -> memoryd::Result<Option<Vec<f32>>> {
                if text.trim().is_empty() {
                    return Ok(None);
                }
                embedder.embed_query(text).map(Some).map_err(failed)
            };
            query.vector = vector(&query.text)?;
            for phrasing in &mut query.phrasings {
                phrasing.vector = vector(&phrasing.text)?;
            }
        }
        Ok(query)
    }

    /// The model that has made the vectors of a store, or the one that is there for a store without any.
    fn model_for(&self, store: &Store) -> memoryd::Result<Option<String>> {
        if let Some(name) = store.vector_model()? {
            return Ok(Some(name));
        }
        Ok(self.automatic()?.and_then(name_of))
    }

    /// The model that was downloaded for whatever comes.
    fn automatic(&self) -> memoryd::Result<Option<Model>> {
        if self.words_only {
            return Ok(None);
        }
        let folder = self.folder.open().map_err(failed)?;
        Ok(AUTOMATIC.into_iter().find(|model| folder.has(*model)))
    }

    /// Says once, where a store begins, that there is more to have.
    pub fn introduce(&self, store: &Store) {
        let has_none = store.vector_model().is_ok_and(|model| model.is_none());
        if has_none && !self.words_only && matches!(self.automatic(), Ok(None)) {
            warn(&format!(
                "searches go by words alone; `memoryd models download` gets a model once, {} MB, with which they also find \
                 what is said in other words or in another language",
                megabytes(Model::DEFAULT)
            ));
        }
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

    /// Gives new passages vectors if the store has some, or can have them without much ado. `before` is what it was before
    /// the write, because a store forgets its model with the last vector. The text is stored either way, so a failure is
    /// only reported.
    pub fn keep_up(&self, store: &Store, before: &Before) {
        let name = match before {
            Before::Embedded(name) => Some(name.clone()),
            Before::Words(passages @ FEW..) => {
                if matches!(self.automatic(), Ok(Some(_))) {
                    warn(&format!(
                        "{passages} passages have no vectors, `memoryd embed` makes them; --words-only is to go without"
                    ));
                }
                None
            }
            Before::Words(_) => self.model_for(store).unwrap_or_default(),
        };
        let Some(name) = name else {
            return;
        };
        let name = name.as_str();
        let embedded = self.embedder_of(name).and_then(|embedder| match embedder {
            Some(embedder) => store.embed_pending(&*embedder),
            None => Ok(0),
        });
        if let Err(error) = embedded {
            warn(&format!(
                "stored, but new text is found by words only: {error}"
            ));
        }
    }

    /// The same for a store that had a model and lost it.
    pub fn restore(&self, store: &Store, before: &Before) {
        if matches!(before, Before::Embedded(_)) {
            self.keep_up(store, before);
        }
    }

    /// `None` when the vectors come from somewhere else, or the model was not downloaded.
    fn embedder_of(&self, name: &str) -> memoryd::Result<Option<Arc<LocalEmbedder>>> {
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

    fn embedder(&self, model: Model) -> memoryd::Result<Arc<LocalEmbedder>> {
        let mut embedder = lock(&self.embedder);
        if let Some((loaded, embedder)) = &*embedder
            && *loaded == model
        {
            return Ok(Arc::clone(embedder));
        }
        let folder = self.folder(model)?;
        let new = LocalEmbedder::new(&folder, model, self.settings()).map_err(failed)?;
        let new = Arc::new(new);
        *embedder = Some((model, Arc::clone(&new)));
        Ok(new)
    }

    fn reranker(&self) -> memoryd::Result<&LocalReranker> {
        if let Some(loaded) = self.reranker.get() {
            return Ok(loaded);
        }
        let folder = self.folder(Model::Reranker)?;
        let loaded =
            LocalReranker::new(&folder, Model::Reranker, self.settings()).map_err(failed)?;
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

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a store records for the vectors of a model.
fn name_of(model: Model) -> Option<String> {
    model.recipe().map(|recipe| recipe.id.into_owned())
}

fn megabytes(model: Model) -> u64 {
    (model.bytes() + 500_000) / 1_000_000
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
    /// Which one makes the vectors. Without it the one the store has, or the first of compact, multilingual and static that is
    /// on this machine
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
            let models = location.models();
            let model = match asked.or(current) {
                Some(model) => model,
                None => models.automatic()?.unwrap_or(Model::DEFAULT),
            };
            let embedder = models.embedder(model)?;
            let model = embedder.recipe().id.clone().into_owned();
            if self.replace && stored.is_some_and(|stored| stored != model) {
                store.clear_vectors()?;
            }
            let embedded = store.embed_pending(&*embedder)?;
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
    ///
    /// Without a name it is compact, which knows a hundred languages. From then on every store that gets text gets vectors of
    /// it as well, except with --words-only. A store with much text that has none yet gets them from `memoryd embed`.
    Download {
        /// Which ones
        #[arg(default_value = "compact")]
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
                    if !folder.has(*model) {
                        warn(&format!(
                            "getting {}, {} MB, from huggingface.co: {}",
                            model.name(),
                            megabytes(*model),
                            model.origin()
                        ));
                    }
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
