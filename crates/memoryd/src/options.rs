use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::redact::Redaction;
use crate::text::Language;
use crate::{Error, Result};

/// How a store is opened.
#[derive(Clone, Debug)]
pub struct Options {
    /// Languages whose stemming and stop words apply. Used when the file is created; an existing store keeps its own,
    /// see [`Store::set_languages`](crate::Store::set_languages).
    pub languages: Vec<Language>,
    /// What happens to secrets in text before it is stored.
    pub redaction: Redaction,
    /// How long a call waits for another process or thread that is writing.
    pub busy_timeout: Duration,
    /// Sizes, weights and thresholds.
    pub tuning: Tuning,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            languages: vec![Language::English],
            redaction: Redaction::Default,
            busy_timeout: Duration::from_secs(10),
            tuning: Tuning::default(),
        }
    }
}

impl Options {
    /// Default options with a custom redaction hook.
    pub fn with_redactor(redactor: impl crate::Redactor + 'static) -> Self {
        Self {
            redaction: Redaction::Custom(Arc::new(redactor)),
            ..Self::default()
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        self.tuning.validate()
    }
}

/// Every constant that shapes splitting and ranking.
///
/// The defaults are starting values and are meant to be tuned on public benchmarks. Nothing here is stored in the file.
/// The passage sizes only affect text written afterwards.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// Passage sizes.
    pub passages: PassageSizes,
    /// Weight of a match by the column it is in.
    pub columns: ColumnWeights,
    /// How much repeating a word adds: the `k1` of BM25.
    pub saturation: f64,
    /// How much a match in a long passage counts less, from 0 to 1: the `b` of BM25.
    pub length_penalty: f64,
    /// A query term that occurs in more than this share of all passages is dropped while a rarer one remains.
    pub common_term_share: f64,
    /// At most this many query terms are scored; the rarest are kept.
    pub max_query_terms: usize,
    /// A stem with at least this many characters also matches longer words that start with it. Shorter stems must match
    /// a whole word, because `car` as a prefix would also find `carbon`.
    pub min_prefix_chars: usize,
    /// A store with fewer passages is scored as if it had this many. Without it the weight of a word that occurs in two
    /// of three passages would be close to zero, and a new store would find nothing.
    pub min_collection: u64,
    /// Lexical evidence a hit needs in [`Mode::Ask`](crate::Mode::Ask), in units of the inverse document frequency of
    /// a word that occurs in exactly one passage.
    pub ask_gate: f64,
    /// The same threshold for [`Mode::Inject`](crate::Mode::Inject).
    pub inject_gate: f64,
    /// Cosine similarity a hit without enough lexical evidence needs in [`Mode::Ask`](crate::Mode::Ask). Similarities
    /// are not comparable between embedding models, so set this for yours.
    pub ask_similarity: f64,
    /// The same threshold for [`Mode::Inject`](crate::Mode::Inject).
    pub inject_similarity: f64,
    /// How many candidates each channel hands to the fusion.
    pub candidates: usize,
    /// How many candidates of one channel may come from the same source, so that a long source cannot crowd out the
    /// others before the fusion.
    pub candidates_per_source: usize,
    /// How many of the strongest facts about each linked entity are followed to their passages, and how many are shown
    /// in the text of an entity hit.
    pub graph_edges: usize,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            passages: PassageSizes::default(),
            columns: ColumnWeights::default(),
            saturation: 1.2,
            length_penalty: 0.75,
            common_term_share: 0.25,
            max_query_terms: 12,
            min_prefix_chars: 4,
            min_collection: 100,
            ask_gate: 0.5,
            inject_gate: 1.95,
            ask_similarity: 0.35,
            inject_similarity: 0.6,
            candidates: 100,
            candidates_per_source: 10,
            graph_edges: 8,
        }
    }
}

impl Tuning {
    fn validate(&self) -> Result<()> {
        let PassageSizes {
            tail,
            target_min,
            target_max,
            max,
        } = self.passages;
        if tail > target_min || target_min > target_max || target_max > max || target_max == 0 {
            return Err(Error::invalid(
                "tuning.passages",
                "needs tail <= target_min <= target_max <= max and target_max > 0",
            ));
        }
        let ColumnWeights {
            title,
            heading,
            body,
            exact,
        } = self.columns;
        // FTS5 divides by a sum that includes the weighted frequency; a zero weight would score a match as nothing.
        if [title, heading, body, exact]
            .iter()
            .any(|weight| !weight.is_finite() || *weight <= 0.0)
        {
            return Err(Error::invalid(
                "tuning.columns",
                "weights must be positive numbers",
            ));
        }
        if !(self.saturation >= 0.0 && self.saturation.is_finite())
            || !(0.0..=1.0).contains(&self.length_penalty)
        {
            return Err(Error::invalid(
                "tuning",
                "saturation must not be negative and length_penalty must be between 0 and 1",
            ));
        }
        let thresholds = [
            self.common_term_share,
            self.ask_gate,
            self.inject_gate,
            self.ask_similarity,
            self.inject_similarity,
        ];
        if thresholds.iter().any(|value| value.is_nan()) {
            return Err(Error::invalid("tuning", "thresholds must be numbers"));
        }
        Ok(())
    }
}

/// Sizes of the passages text is split into, in Unicode scalar values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PassageSizes {
    /// A passage at the end of a section that is shorter than this joins the previous one.
    pub tail: usize,
    /// A passage shorter than this takes the next block even beyond `target_max`, up to `max`.
    pub target_min: usize,
    /// A passage of at least `target_min` does not grow beyond this.
    pub target_max: usize,
    /// No passage is longer. Longer paragraphs are split at sentences.
    pub max: usize,
}

impl Default for PassageSizes {
    fn default() -> Self {
        Self {
            tail: 200,
            target_min: 400,
            target_max: 900,
            max: 1300,
        }
    }
}

/// Weight of a match by the column of the text index it is in.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnWeights {
    /// The title of the source.
    pub title: f64,
    /// The headings above the passage.
    pub heading: f64,
    /// The passage itself.
    pub body: f64,
    /// Identifiers as typed: paths, symbols, version numbers, error codes.
    pub exact: f64,
}

impl Default for ColumnWeights {
    fn default() -> Self {
        Self {
            title: 4.0,
            heading: 3.0,
            body: 1.0,
            exact: 2.0,
        }
    }
}
