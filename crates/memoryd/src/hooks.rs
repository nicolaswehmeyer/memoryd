//! What a caller can plug in to use models of their own. The library has none and calls these only when asked to.

use crate::{Error, Missing, PassageVector, Result, Store};

/// Passages embedded and stored in one step of [`Store::embed_pending`].
const EMBED_BATCH: usize = 256;

/// Why a model of the caller failed.
pub type ModelError = Box<dyn std::error::Error + Send + Sync>;

/// An embedding model.
///
/// [`Store::embed_pending`] gives every passage a vector with it. The vector of a query is an argument like any other:
///
/// ```
/// use memoryd::{Document, Embedder, ModelError, Options, Query, Store};
///
/// /// Counts two letters. A real one calls a model.
/// struct Letters;
///
/// impl Embedder for Letters {
///     fn model(&self) -> &str {
///         "letters@1"
///     }
///
///     fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
///         texts.iter().map(|text| self.embed_query(text)).collect()
///     }
///
///     fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
///         let count = |letter| 1.0 + text.matches(letter).count() as f32;
///         Ok(vec![count('a'), count('e')])
///     }
/// }
///
/// # let directory = tempfile::tempdir()?;
/// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
/// store.put_document(&Document::new("note", "The heron nests in March."))?;
/// assert_eq!(store.embed_pending(&Letters)?, 1);
///
/// let question = "a bird in spring";
/// let hits = store.search(Query::new(question).vector(Letters.embed_query(question)?))?;
/// assert_eq!(hits.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
/// ```
pub trait Embedder {
    /// Name of the model, with everything that changes its vectors, such as a revision. A store takes the vectors of one
    /// model only.
    fn model(&self) -> &str;

    /// A vector for each text, in the same order.
    ///
    /// # Errors
    ///
    /// Whatever goes wrong in the model. The call to the store then fails with [`Error::Model`].
    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError>;

    /// The vector of a question. Some models want another instruction in front of it than in front of a passage.
    ///
    /// # Errors
    ///
    /// Whatever goes wrong in the model.
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError>;
}

/// A model that reads a question and a passage together and says how well the passage answers it, usually a cross-encoder.
/// See [`Store::search_reranked`].
pub trait Reranker {
    /// A score for each passage, in the same order; higher is better. Only their order counts, so they need no particular
    /// range. A turn has its author in front, as in [`PendingVector::text_to_embed`](crate::PendingVector::text_to_embed).
    ///
    /// The same input should give the same scores, or two equal searches can differ.
    ///
    /// # Errors
    ///
    /// Whatever goes wrong in the model. The search then fails with [`Error::Model`].
    fn score(&self, query: &str, passages: &[String]) -> Result<Vec<f64>, ModelError>;
}

/// Models of the caller.
impl Store {
    /// Gives every passage without a vector one, and returns how many there were.
    ///
    /// The model runs outside of any transaction, so other reads and writes go on, and what was done before an error
    /// stays. The texts are those of [`PendingVector::text_to_embed`](crate::PendingVector::text_to_embed).
    ///
    /// # Errors
    ///
    /// [`Error::Model`] when the model fails or returns another number of vectors than it got texts, and the errors of
    /// [`put_vectors`](Self::put_vectors).
    pub fn embed_pending(&self, embedder: &dyn Embedder) -> Result<usize> {
        let _call = self.calls.enter()?;
        let mut embedded = 0;
        loop {
            let pending = self.pending_vectors(EMBED_BATCH)?;
            if pending.is_empty() {
                return Ok(embedded);
            }
            let texts: Vec<String> = pending.iter().map(|p| p.text_to_embed()).collect();
            let vectors = embedder.embed_passages(&texts).map_err(Error::Model)?;
            check_count("vectors", vectors.len(), texts.len())?;
            let vectors: Vec<PassageVector> = pending
                .into_iter()
                .zip(vectors)
                .map(|(passage, vector)| {
                    PassageVector::new(passage.reference, vector).part(passage.part)
                })
                .collect();
            match self.put_vectors(embedder.model(), &vectors) {
                Ok(()) => embedded += vectors.len(),
                // A passage was replaced or deleted in the meantime. It is not pending any more, the others still are.
                Err(Error::NotFound(
                    Missing::Source(_) | Missing::Item(_) | Missing::Part { .. },
                )) => {}
                Err(error) => return Err(error),
            }
        }
    }
}

pub(crate) fn check_count(what: &str, given: usize, expected: usize) -> Result<()> {
    if given == expected {
        return Ok(());
    }
    let reason = format!("the model returned {given} {what} for {expected} texts");
    Err(Error::Model(reason.into()))
}
