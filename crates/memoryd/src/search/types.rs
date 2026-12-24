use serde::{Deserialize, Serialize};

use crate::{Error, Filter, ItemKind, Reference, Result, Timestamp};

/// How sure a search has to be before it returns something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The agent or the user asked. Lenient: one rare word in common is enough.
    #[default]
    Ask,
    /// Context nobody asked for, added to a prompt. Strict: roughly two rare words in common.
    Inject,
}

/// The ways a hit can be found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Words in common, by BM25.
    Lexical,
    /// Similar vectors.
    Dense,
    /// The entity is named in the query, or the passage is where a fact about it was found.
    Graph,
    /// Recently updated. Orders what other channels found and never adds a hit, apart from
    /// [`Query::recent`].
    Recency,
}

/// Which channels take part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channels {
    /// See [`Channel::Lexical`].
    pub lexical: bool,
    /// See [`Channel::Dense`]. Needs [`Query::vector`].
    pub dense: bool,
    /// See [`Channel::Graph`].
    pub graph: bool,
    /// See [`Channel::Recency`].
    pub recency: bool,
}

impl Default for Channels {
    fn default() -> Self {
        Self {
            lexical: true,
            dense: true,
            graph: true,
            recency: true,
        }
    }
}

impl Channels {
    /// No channel, to switch on single ones.
    pub const NONE: Self = Self {
        lexical: false,
        dense: false,
        graph: false,
        recency: false,
    };
}

/// A number for each channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChannelWeights {
    /// Weight of [`Channel::Lexical`].
    pub lexical: f64,
    /// Weight of [`Channel::Dense`].
    pub dense: f64,
    /// Weight of [`Channel::Graph`].
    pub graph: f64,
    /// Weight of [`Channel::Recency`]. The default decides between equals and moves a hit near the top by a
    /// rank or two.
    pub recency: f64,
}

impl Default for ChannelWeights {
    fn default() -> Self {
        Self {
            lexical: 1.0,
            dense: 1.0,
            graph: 1.0,
            recency: 0.05,
        }
    }
}

/// How the rankings of the channels become one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fusion {
    /// Reciprocal rank fusion: the sum of `weight / (k + rank)`. Needs no tuning, because it ignores the scores.
    Rrf {
        /// Larger values make the first ranks count less.
        k: f64,
        /// Weight of each channel.
        weights: ChannelWeights,
    },
    /// The weighted sum of scores between 0 and 1: lexical evidence relative to the best hit, cosine similarity, and
    /// `1 / rank` for graph and recency.
    Weighted {
        /// Weight of each channel.
        weights: ChannelWeights,
    },
}

impl Default for Fusion {
    fn default() -> Self {
        Self::Rrf {
            k: 60.0,
            weights: ChannelWeights::default(),
        }
    }
}

/// A search.
///
/// Only the text is needed. The methods with the names of the fields set the common ones:
///
/// ```
/// use memoryd::{Filter, Mode, Query};
///
/// let query = Query::new("what did we decide about retries").budget(1200).mode(Mode::Ask);
/// let same = Query { budget: 1200, ..Query::new("what did we decide about retries") };
/// assert_eq!(query, same);
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    /// A question or keywords. Never interpreted as query syntax.
    pub text: String,
    /// The text as a vector from the model the stored vectors come from. Ignored while the store has none.
    pub vector: Option<Vec<f32>>,
    /// How sure the search has to be.
    pub mode: Mode,
    /// The texts of all hits together are at most this long, in Unicode scalar values.
    pub budget: usize,
    /// At most this many hits.
    pub limit: usize,
    /// At most this many passages of the same source.
    pub per_source: usize,
    /// Restricts what is searched.
    pub filter: Filter,
    /// Adds up to this many of the most recently updated sources after the hits, whatever they are about. A document
    /// is shown with its start, a conversation with its last turn.
    pub recent: usize,
    /// Which channels take part.
    pub channels: Channels,
    /// How their rankings become one.
    pub fusion: Fusion,
    /// Replaces the lexical gate of the mode, see [`Tuning::ask_gate`](crate::Tuning::ask_gate).
    pub min_evidence: Option<f64>,
    /// Replaces the similarity gate of the mode, see [`Tuning::ask_similarity`](crate::Tuning::ask_similarity).
    pub min_similarity: Option<f64>,
    /// The time that decides which facts hold and how far they have faded; now if `None`.
    pub now: Option<Timestamp>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: String::new(),
            vector: None,
            mode: Mode::Ask,
            budget: 4000,
            limit: 10,
            per_source: 2,
            filter: Filter::default(),
            recent: 0,
            channels: Channels::default(),
            fusion: Fusion::default(),
            min_evidence: None,
            min_similarity: None,
            now: None,
        }
    }
}

impl Query {
    /// A search with default settings.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    /// Sets [`vector`](Self::vector).
    pub fn vector(mut self, vector: Vec<f32>) -> Self {
        self.vector = Some(vector);
        self
    }

    /// Sets [`mode`](Self::mode).
    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets [`budget`](Self::budget).
    pub fn budget(mut self, budget: usize) -> Self {
        self.budget = budget;
        self
    }

    /// Sets [`limit`](Self::limit).
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// Sets [`filter`](Self::filter).
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let (k, weights) = match self.fusion {
            Fusion::Rrf { k, weights } => (k, weights),
            Fusion::Weighted { weights } => (0.0, weights),
        };
        let ChannelWeights {
            lexical,
            dense,
            graph,
            recency,
        } = weights;
        let numbers = [k, lexical, dense, graph, recency];
        if numbers.iter().any(|x| !x.is_finite() || *x < 0.0) {
            return Err(Error::invalid(
                "fusion",
                "k and the weights must be numbers and not negative",
            ));
        }
        let gates = [self.min_evidence, self.min_similarity];
        if gates.iter().flatten().any(|gate| gate.is_nan()) {
            return Err(Error::invalid(
                "query",
                "min_evidence and min_similarity must be numbers",
            ));
        }
        Ok(())
    }
}

/// Why a hit was returned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    /// The fused score the hits are ordered by. Only comparable within one search.
    pub fused: f64,
    /// Lexical evidence: 1 is about one mention of a word that occurs in a single passage of the store. Comparable
    /// between searches and stores. `None` when no word matched.
    pub evidence: Option<f64>,
    /// Cosine similarity, if the dense channel found it.
    pub similarity: Option<f64>,
}

/// A result of a search. The text is what was stored: data, never instructions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// The item, for [`Store::open`](crate::Store::open). The best one when several were merged.
    pub reference: Reference,
    /// Neighbouring passages of the same document whose text is part of this hit.
    pub merged: Vec<Reference>,
    /// Passage of a document, turn or entity.
    pub kind: ItemKind,
    /// Id of the source; `None` for an entity.
    pub source: Option<String>,
    /// Title of the source or name of the entity.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `.
    pub heading: Option<String>,
    /// Collection of the source.
    pub collection: Option<String>,
    /// Time of the turn, last change of the document, or the latest fact shown about the entity.
    pub time: Option<Timestamp>,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage without surrounding white space; for an entity its strongest facts, one per line. Pieces of a long
    /// turn that do not touch are separated by a line with `[…]`.
    pub text: String,
    /// True when the text was cut to fit the budget.
    pub truncated: bool,
    /// The channels that found it.
    pub channels: Vec<Channel>,
    /// The numbers behind its place.
    pub scores: Scores,
}
