//! Vectors for the dense arms, from two small models that run on the CPU.

use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use clap::ValueEnum;
use memoryd::{PassageVector, Reference, Store};
use serde::{Deserialize, Serialize};

use crate::fetch::{self, Download};

#[cfg(feature = "dense")]
mod backend;

/// Passages embedded and stored in one call.
const BATCH: usize = 2048;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    /// Averages a vector for every word.
    Static,
    /// Six layers that see the whole text.
    Transformer,
    /// Twelve such layers.
    Bge,
}

impl Model {
    pub const ALL: [Self; 3] = [Self::Static, Self::Transformer, Self::Bge];

    pub fn name(self) -> &'static str {
        match self {
            Self::Static => "minishlab/potion-retrieval-32M",
            Self::Transformer => "Snowflake/snowflake-arctic-embed-xs",
            Self::Bge => "BAAI/bge-small-en-v1.5",
        }
    }

    pub fn files(self) -> &'static [Download] {
        match self {
            Self::Static => &fetch::STATIC_MODEL,
            Self::Transformer => &fetch::TRANSFORMER_MODEL,
            Self::Bge => &fetch::BGE_MODEL,
        }
    }

    /// Name of the file with the vectors computed so far.
    #[cfg(feature = "dense")]
    fn vector_file(self) -> &'static str {
        match self {
            Self::Static => "static.bin",
            Self::Transformer => "transformer.bin",
            Self::Bge => "bge.bin",
        }
    }

    /// What the model wants in front of a question.
    #[cfg(feature = "dense")]
    fn query_prefix(self) -> &'static str {
        match self {
            Self::Static => "",
            Self::Transformer | Self::Bge => {
                "Represent this sentence for searching relevant passages: "
            }
        }
    }
}

/// How fast a model is, without the cache.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmbeddingSpeed {
    pub model: Model,
    pub threads: usize,
    pub passages_per_second: f64,
    /// Milliseconds for one question on one thread, median.
    pub question_ms: f64,
}

pub struct Embedder {
    pub model: Model,
    #[cfg(feature = "dense")]
    backend: backend::Backend,
    /// Without the feature there is no way to make one.
    #[cfg(not(feature = "dense"))]
    never: std::convert::Infallible,
}

#[cfg(feature = "dense")]
impl Embedder {
    pub fn load(cache: &Path, model: Model) -> Result<Self> {
        Ok(Self {
            model,
            backend: backend::Backend::load(cache, model)?,
        })
    }

    /// The vector of a question.
    pub fn embed(&self, question: &str) -> Result<Vec<f32>> {
        let text = format!("{}{question}", self.model.query_prefix());
        Ok(self.backend.embed(&[text])?.swap_remove(0))
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        self.backend.embed(texts)
    }

    pub fn speed(&self, passages: &[String], questions: &[String]) -> Result<EmbeddingSpeed> {
        let start = Instant::now();
        self.backend.compute(passages)?;
        let seconds = start.elapsed().as_secs_f64();
        let mut times = Vec::new();
        for question in questions {
            let start = Instant::now();
            self.backend.compute(std::slice::from_ref(question))?;
            times.push(crate::run::milliseconds(start));
        }
        times.sort_by(f64::total_cmp);
        Ok(EmbeddingSpeed {
            model: self.model,
            threads: self.backend.threads(),
            passages_per_second: passages.len() as f64 / seconds,
            question_ms: crate::metrics::percentile(&times, 0.5),
        })
    }
}

#[cfg(not(feature = "dense"))]
impl Embedder {
    pub fn load(_cache: &Path, _model: Model) -> Result<Self> {
        anyhow::bail!("the dense arms need a build with `--features dense`")
    }

    pub fn embed(&self, _question: &str) -> Result<Vec<f32>> {
        match self.never {}
    }

    fn embed_passages(&self, _texts: &[String]) -> Result<Vec<Vec<f32>>> {
        match self.never {}
    }

    pub fn speed(&self, _passages: &[String], _questions: &[String]) -> Result<EmbeddingSpeed> {
        match self.never {}
    }
}

impl Embedder {
    /// Gives every passage of a store that has none a vector of its text. Returns the milliseconds spent in the store.
    ///
    /// `author` can name who wrote a passage; the name is then put in front of the text that is embedded.
    pub fn embed_store(
        &self,
        store: &Store,
        author: impl Fn(&Reference) -> Option<String>,
    ) -> Result<f64> {
        let mut storing = 0.0;
        loop {
            let start = Instant::now();
            let pending = store.pending_vectors(BATCH)?;
            storing += crate::run::milliseconds(start);
            if pending.is_empty() {
                return Ok(storing);
            }
            let texts: Vec<String> = pending
                .iter()
                .map(|passage| match author(&passage.reference) {
                    Some(name) => format!("{name}: {}", passage.text),
                    None => passage.text.clone(),
                })
                .collect();
            let vectors: Vec<PassageVector> = pending
                .into_iter()
                .zip(self.embed_passages(&texts)?)
                .map(|(passage, vector)| PassageVector {
                    reference: passage.reference,
                    part: passage.part,
                    vector,
                })
                .collect();
            let start = Instant::now();
            store.put_vectors(self.model.name(), &vectors)?;
            storing += crate::run::milliseconds(start);
        }
    }
}
