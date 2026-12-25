use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::vectors::check_query;
use crate::{Error, Filter, ItemKind, Reference, Result, Timestamp};

/// A hit is rarely shorter, so a budget holds at most so many of this length.
const SHORT_HIT_CHARS: usize = 50;

/// How sure a search has to be before it returns something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Mode {
    /// The agent or the user asked. Lenient: a good part of what the query says is enough.
    #[default]
    Ask,
    /// Context nobody asked for, added to a prompt. Strict: the hit must contain most of what the query says, or most
    /// of its rarest words when the query is long.
    Inject,
    /// Somebody is typing. Every word of the query is the start of a word, and a hit has them all, in its text, its
    /// title or its author. A single letter or digit in front of another word has to be a word itself. At the end,
    /// where it can become anything, it is not needed, but what has it as a word comes before the rest. `C++` and `C#`
    /// are words. Words are compared as they are written, without stems and [hints](crate::Hint). In a store with
    /// German `muell` also finds `Müll`, and `müll` finds `Muell`.
    ///
    /// A title that is just what was typed comes first, however many longer ones there are. Then come titles with more
    /// of the words in full, other titles, and passages in the same way; among equals the newer one comes first. A
    /// title is shown once, with the start of its document or the last turn of its conversation. The other passages of
    /// that source are hits when they have the words themselves. Of each kind only the matches stored last are looked
    /// at, a few hundred of them, which bounds the time in a large store. Vectors, channels, fusion and thresholds have
    /// no effect; filters, limits and [`Query::recent`] do. Set [`Query::per_source`] to 1 for one hit per source.
    ///
    /// Needs an index that a store has [only on request](crate::Store::set_typeahead). Without it the search is an
    /// error, which in a search over several stores names the one that has none.
    Typeahead,
}

/// The ways a hit can be found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Channel {
    /// Words in common, by BM25.
    Lexical,
    /// Similar vectors.
    Dense,
    /// A fact about an entity named in the query, and more of it than that entity: the other one, or a word of the
    /// relation or the object. When the query is nothing but names, every fact about them. Finds the passages the facts
    /// come from and the entities themselves.
    Graph,
    /// Recently updated. Orders what other channels found and never adds a hit, apart from
    /// [`Query::recent`].
    Recency,
    /// From a time the query names, such as `in March 2026` or `two weeks ago`. Orders what other channels found and never
    /// adds a hit.
    Dates,
    /// The turn before or after a hit: the question it answers, or the answer. Raises what other channels found, and in
    /// [`Mode::Ask`] also finds turns of its own, unless the query says what is
    /// [good](Query::min_evidence) [enough](Query::min_similarity) or how [sure](Query::min_confidence) to be.
    Neighbours,
}

/// Which channels take part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Channels {
    /// See [`Channel::Lexical`].
    pub lexical: bool,
    /// See [`Channel::Dense`]. Needs [`Query::vector`].
    pub dense: bool,
    /// See [`Channel::Graph`].
    pub graph: bool,
    /// See [`Channel::Recency`].
    pub recency: bool,
    /// See [`Channel::Dates`].
    pub dates: bool,
    /// See [`Channel::Neighbours`].
    pub neighbours: bool,
}

impl Default for Channels {
    fn default() -> Self {
        Self {
            lexical: true,
            dense: true,
            graph: true,
            recency: true,
            dates: true,
            neighbours: true,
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
        dates: false,
        neighbours: false,
    };
}

/// A number for each channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChannelWeights {
    /// Weight of [`Channel::Lexical`].
    pub lexical: f64,
    /// Weight of [`Channel::Dense`]. The default takes the nearest passage as seriously as the one with the best words.
    pub dense: f64,
    /// Weight of [`Channel::Graph`]. The default lifts passages that also match in words and puts the others behind
    /// them.
    pub graph: f64,
    /// Weight of [`Channel::Recency`]. The default decides between equals and between hits further down.
    pub recency: f64,
    /// Weight of [`Channel::Dates`]. The full weight is for the days the query names, and it fades within some weeks after
    /// them, because things are told later than they happen.
    pub dates: f64,
    /// The share of a hit's score that the turns beside it get, in both kinds of [`Fusion`]. A turn of 200 characters gets
    /// half of it, a shorter one more and a longer one less, because a short answer says little without its question.
    pub neighbours: f64,
}

impl ChannelWeights {
    /// The value of [`ChannelWeights::default`].
    pub const DEFAULT: Self = Self {
        lexical: 1.0,
        dense: 1.0,
        graph: 0.5,
        recency: 0.05,
        dates: 0.3,
        neighbours: 0.5,
    };
}

impl Default for ChannelWeights {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// How the rankings of the channels become one.
///
/// ```
/// use memoryd::{ChannelWeights, Fusion};
///
/// let fusion = Fusion::rrf().k(20.0);
/// assert_eq!(fusion, Fusion::Rrf { k: 20.0, weights: ChannelWeights::DEFAULT });
/// # assert_eq!(serde_json::from_str::<Fusion>(r#"{"rrf":{"k":20.0}}"#).unwrap(), fusion);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
#[non_exhaustive]
pub enum Fusion {
    /// Reciprocal rank fusion: the sum of `weight / (k + rank)`. Looks at the order only, so the first two of a channel
    /// are as far apart when one is much better as when they are nearly equal.
    Rrf {
        /// Larger values make the first ranks count less. [`Fusion::DEFAULT_K`] in JSON without it.
        #[serde(default = "default_k")]
        k: f64,
        /// Weight of each channel. The defaults in JSON without it.
        #[serde(default)]
        weights: ChannelWeights,
    },
    /// The weighted sum of scores between 0 and 1. The default.
    ///
    /// - Words: BM25 relative to the best passage.
    /// - Vectors: how far the similarity is above the average of all passages that were searched, relative to the best
    ///   one. That makes models comparable that put unrelated texts at 0.1 and at 0.7.
    /// - Graph and recency, which only have an order: `1 / rank`.
    /// - Dates: 1 within the days the query names, less after them.
    Weighted {
        /// Weight of each channel. The defaults in JSON without it.
        #[serde(default)]
        weights: ChannelWeights,
    },
}

fn default_k() -> f64 {
    Fusion::DEFAULT_K
}

impl Default for Fusion {
    fn default() -> Self {
        Self::weighted()
    }
}

impl Fusion {
    /// The `k` of reciprocal rank fusion where none is given. The paper that introduced it has 60. On the benchmarks of this
    /// repository the first ranks deserve more weight than that.
    pub const DEFAULT_K: f64 = 5.0;

    /// Reciprocal rank fusion with the default `k` and weights.
    pub const fn rrf() -> Self {
        Self::Rrf {
            k: Self::DEFAULT_K,
            weights: ChannelWeights::DEFAULT,
        }
    }

    /// The weighted sum with the default weights.
    pub const fn weighted() -> Self {
        Self::Weighted {
            weights: ChannelWeights::DEFAULT,
        }
    }

    /// Sets `k`. Does nothing for a weighted sum, which has none.
    pub fn k(mut self, value: f64) -> Self {
        if let Self::Rrf { k, .. } = &mut self {
            *k = value;
        }
        self
    }

    pub(super) fn channel_weights(&self) -> &ChannelWeights {
        let (Self::Rrf { weights, .. } | Self::Weighted { weights }) = self;
        weights
    }

    /// Sets the weight of each channel.
    pub fn weights(mut self, value: ChannelWeights) -> Self {
        let (Self::Rrf { weights, .. } | Self::Weighted { weights }) = &mut self;
        *weights = value;
        self
    }
}

/// One phrasing of a question.
#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    pub(super) text: &'a str,
    pub(super) vector: Option<&'a Vec<f32>>,
}

/// Another way to ask what a [`Query`] asks. In JSON a text, or an object with a text and a vector.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "PhrasingForm")]
#[non_exhaustive]
pub struct Phrasing {
    /// Like [`Query::text`].
    pub text: String,
    /// Like [`Query::vector`], for this text.
    pub vector: Option<Vec<f32>>,
}

impl Phrasing {
    /// Without a vector.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            vector: None,
        }
    }

    /// Sets [`vector`](Self::vector).
    pub fn vector(mut self, vector: Vec<f32>) -> Self {
        self.vector = Some(vector);
        self
    }
}

impl<T: Into<String>> From<T> for Phrasing {
    fn from(text: T) -> Self {
        Self::new(text)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum PhrasingForm {
    Text(String),
    Whole {
        text: String,
        vector: Option<Vec<f32>>,
    },
}

impl From<PhrasingForm> for Phrasing {
    fn from(form: PhrasingForm) -> Self {
        match form {
            PhrasingForm::Text(text) => Self::new(text),
            PhrasingForm::Whole { text, vector } => Self { text, vector },
        }
    }
}

/// A search.
///
/// Only the text is needed. Every other field has a method of the same name that sets it. In JSON a field that does not
/// exist is an error, so that a misspelt setting does not go unnoticed.
///
/// ```
/// use memoryd::{Filter, Mode, Query};
///
/// let query = Query::new("what did we decide about retries")
///     .budget(1200)
///     .mode(Mode::Ask)
///     .filter(Filter::default().collections(["payments"]));
/// # assert_eq!(query.budget, Some(1200));
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    /// A question or keywords. Never interpreted as query syntax.
    pub text: String,
    /// The text as a vector from the model the stored vectors come from. Not compared with anything while the store has
    /// none.
    ///
    /// In [`Mode::Ask`] it finds passages that have no word in common with the query, in [`Mode::Inject`] only those that are
    /// [similar enough](Self::min_similarity). In both it takes part in the order.
    pub vector: Option<Vec<f32>>,
    /// The same question in other words or other languages, at most [`MAX_PHRASINGS`](Self::MAX_PHRASINGS). Words cannot be
    /// found across languages, so whoever knows which languages the stored text may be in can ask in each of them.
    ///
    /// Every phrasing is searched on its own, as if it were the only one, and has to be good enough on its own: matches with
    /// several never add up. A hit has the best evidence, similarity and confidence that any phrasing gives it, so another
    /// phrasing never lowers them, and [`Hit::phrasing`] says which one it was. The limits count for the merged result. A search
    /// takes as long as one for each phrasing. Not for [`Mode::Typeahead`].
    pub phrasings: Vec<Phrasing>,
    /// How sure the search has to be.
    pub mode: Mode,
    /// The texts of all hits together are at most this long, in Unicode scalar values. The search fills it with the next
    /// best hits as far as there are any. `None`: no limit, and no hit is cut.
    pub budget: Option<usize>,
    /// At most this many hits, up to [`MAX_LIMIT`](Self::MAX_LIMIT). `None`: as many as fit into the budget, and
    /// [`DEFAULT_LIMIT`](Self::DEFAULT_LIMIT) without a budget.
    pub limit: Option<usize>,
    /// At most this many passages of the same source.
    pub per_source: usize,
    /// Restricts what is searched.
    pub filter: Filter,
    /// Adds up to this many of the most recently updated sources after the hits, whatever they are about. A document
    /// is shown with its start, a conversation with its last turn.
    pub recent: usize,
    /// Collections whose sources come first among the [`recent`](Self::recent) ones, each with those below it as in
    /// [`Filter::collection_prefixes`]. Others fill up what is left. Empty for no preference.
    pub recent_collections: Vec<String>,
    /// Whether hits come with the metadata of their source and of their turn. Off by default, because it can be larger
    /// than the text and does not count for the budget.
    pub metadata: bool,
    /// Which channels take part.
    pub channels: Channels,
    /// How their rankings become one.
    pub fusion: Fusion,
    /// The [evidence](Scores::evidence) from which words alone are enough. Replaces the gate of the mode, including the
    /// number of words [`Mode::Inject`] wants.
    pub min_evidence: Option<f64>,
    /// The cosine similarity from which a vector alone is enough. Depends on the embedding model: look at the similarity
    /// of texts that have nothing to do with each other and stay above it. With a value above 1 vectors only take part in
    /// the order.
    ///
    /// Without it every similarity is enough in [`Mode::Ask`], as the best hits come first anyway. [`Mode::Inject`] takes
    /// the value [the store has for its model](crate::Store::set_min_similarity), and without one a vector alone is never
    /// enough.
    pub min_similarity: Option<f64>,
    /// The [confidence](Scores::confidence) a hit must have on top of everything else. For a caller who would rather hear
    /// nothing than something beside the point: the result is empty when nothing reaches it. Hits without a confidence
    /// are left out, which are entities and the turns beside a hit; those of [`recent`](Self::recent) stay.
    ///
    /// Every value also loses answers. `docs/design.md` has a table of how many.
    pub min_confidence: Option<f64>,
    /// The time that decides which facts hold, how far they have faded, and what `last month` in the query means; now if
    /// `None`.
    pub now: Option<Timestamp>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: String::new(),
            vector: None,
            phrasings: Vec::new(),
            mode: Mode::Ask,
            budget: Some(Self::DEFAULT_BUDGET),
            limit: None,
            per_source: Self::DEFAULT_PER_SOURCE,
            filter: Filter::default(),
            recent: 0,
            recent_collections: Vec::new(),
            metadata: false,
            channels: Channels::default(),
            fusion: Fusion::default(),
            min_evidence: None,
            min_similarity: None,
            min_confidence: None,
            now: None,
        }
    }
}

impl Query {
    /// The [`budget`](Self::budget) of [`Query::default`].
    pub const DEFAULT_BUDGET: usize = 4000;
    /// The number of hits when a query has neither a [`limit`](Self::limit) nor a [`budget`](Self::budget).
    pub const DEFAULT_LIMIT: usize = 10;
    /// The most [`phrasings`](Self::phrasings) besides the text itself.
    pub const MAX_PHRASINGS: usize = 7;
    /// The highest [`limit`](Self::limit).
    pub const MAX_LIMIT: usize = 10_000;
    /// The [`per_source`](Self::per_source) of [`Query::default`]. The evidence for a question
    /// is often in several turns of one conversation, but no source should fill the whole result.
    pub const DEFAULT_PER_SOURCE: usize = 8;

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

    /// Sets [`phrasings`](Self::phrasings).
    ///
    /// ```
    /// use memoryd::Query;
    ///
    /// let query = Query::new("When is the dentist appointment?")
    ///     .phrasings(["Wann ist der Zahnarzttermin?", "¿Cuándo es la cita con el dentista?"]);
    /// # assert_eq!(query.phrasings.len(), 2);
    /// ```
    pub fn phrasings<T: Into<Phrasing>>(mut self, phrasings: impl IntoIterator<Item = T>) -> Self {
        self.phrasings = phrasings.into_iter().map(Into::into).collect();
        self
    }

    /// Sets [`mode`](Self::mode).
    pub fn mode(mut self, mode: Mode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets [`budget`](Self::budget).
    pub fn budget(mut self, budget: usize) -> Self {
        self.budget = Some(budget);
        self
    }

    /// Sets no [`budget`](Self::budget), so no hit is cut.
    pub fn no_budget(mut self) -> Self {
        self.budget = None;
        self
    }

    /// The same search for [`Store::render`](crate::Store::render), which keeps to the budget itself: without a budget, and
    /// with a limit for as many hits as could fit into it.
    pub fn for_context(self) -> Self {
        let limit = self.depth().max(Self::DEFAULT_LIMIT).min(self.most_hits());
        self.no_budget().limit(limit)
    }

    /// Sets [`limit`](Self::limit).
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Sets [`filter`](Self::filter).
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }

    /// Sets [`per_source`](Self::per_source).
    pub fn per_source(mut self, per_source: usize) -> Self {
        self.per_source = per_source;
        self
    }

    /// Sets [`recent`](Self::recent).
    pub fn recent(mut self, recent: usize) -> Self {
        self.recent = recent;
        self
    }

    /// Sets [`recent_collections`](Self::recent_collections).
    pub fn recent_collections<T: Into<String>>(
        mut self,
        labels: impl IntoIterator<Item = T>,
    ) -> Self {
        self.recent_collections = labels.into_iter().map(Into::into).collect();
        self
    }

    /// Sets [`metadata`](Self::metadata).
    pub fn metadata(mut self, metadata: bool) -> Self {
        self.metadata = metadata;
        self
    }

    /// Sets [`channels`](Self::channels).
    pub fn channels(mut self, channels: Channels) -> Self {
        self.channels = channels;
        self
    }

    /// Sets [`fusion`](Self::fusion).
    pub fn fusion(mut self, fusion: Fusion) -> Self {
        self.fusion = fusion;
        self
    }

    /// Sets [`min_confidence`](Self::min_confidence).
    pub fn min_confidence(mut self, confidence: f64) -> Self {
        self.min_confidence = Some(confidence);
        self
    }

    /// Sets [`min_evidence`](Self::min_evidence).
    pub fn min_evidence(mut self, evidence: f64) -> Self {
        self.min_evidence = Some(evidence);
        self
    }

    /// Sets [`min_similarity`](Self::min_similarity).
    pub fn min_similarity(mut self, similarity: f64) -> Self {
        self.min_similarity = Some(similarity);
        self
    }

    /// Sets [`now`](Self::now).
    pub fn now(mut self, now: Timestamp) -> Self {
        self.now = Some(now);
        self
    }

    /// How many hits a result can have.
    pub(super) fn most_hits(&self) -> usize {
        match (self.limit, self.budget) {
            (Some(limit), _) => limit,
            (None, Some(_)) => Self::MAX_LIMIT,
            (None, None) => Self::DEFAULT_LIMIT,
        }
    }

    /// How many candidates the result can use.
    pub(super) fn depth(&self) -> usize {
        let fitting = self.budget.map_or(0, |budget| budget / SHORT_HIT_CHARS);
        self.limit.unwrap_or(fitting).min(Self::MAX_LIMIT)
    }

    /// The text and the other phrasings.
    pub(super) fn asked(&self) -> impl Iterator<Item = Asked<'_>> {
        let first = Asked {
            text: &self.text,
            vector: self.vector.as_ref(),
        };
        let others = self.phrasings.iter().map(|phrasing| Asked {
            text: &phrasing.text,
            vector: phrasing.vector.as_ref(),
        });
        std::iter::once(first).chain(others)
    }

    pub(crate) fn validate(&self) -> Result<()> {
        if self.limit.is_some_and(|limit| limit > Self::MAX_LIMIT) {
            return Err(Error::invalid(
                "query.limit",
                format!("must not be more than {}", Self::MAX_LIMIT),
            ));
        }
        let (k, weights) = match self.fusion {
            Fusion::Rrf { k, weights } => (k, weights),
            Fusion::Weighted { weights } => (0.0, weights),
        };
        let ChannelWeights {
            lexical,
            dense,
            graph,
            recency,
            dates,
            neighbours,
        } = weights;
        let numbers = [k, lexical, dense, graph, recency, dates, neighbours];
        if numbers.iter().any(|x| !x.is_finite() || *x < 0.0) {
            return Err(Error::invalid(
                "query.fusion",
                "k and the weights must be numbers and not negative",
            ));
        }
        for (field, gate) in [
            ("query.min_evidence", self.min_evidence),
            ("query.min_confidence", self.min_confidence),
            ("query.min_similarity", self.min_similarity),
        ] {
            if gate.is_some_and(f64::is_nan) {
                return Err(Error::invalid(field, "must be a number"));
            }
        }
        if self.phrasings.len() > Self::MAX_PHRASINGS {
            return Err(Error::invalid(
                "query.phrasings",
                format!("must not be more than {}", Self::MAX_PHRASINGS),
            ));
        }
        if self.mode == Mode::Typeahead && !self.phrasings.is_empty() {
            return Err(Error::invalid(
                "query.phrasings",
                "are for whole questions and not for typeahead",
            ));
        }
        for asked in self.asked() {
            if let Some(vector) = asked.vector {
                check_query(vector)?;
            }
        }
        Ok(())
    }
}

impl From<&str> for Query {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<String> for Query {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&Self> for Query {
    fn from(query: &Self) -> Self {
        query.clone()
    }
}

/// Why a hit was returned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Scores {
    /// The fused score that orders the passages. Only comparable within one search.
    pub fused: f64,
    /// How much of the query the passage contains, from 0 to 1: the weight of the query's words it has, compared with the
    /// weight of the query's rarest words. Neither the length of the passage nor how often a word occurs matters.
    /// `None` when no word matched, or only the name of the turn's author.
    pub evidence: Option<f64>,
    /// Cosine similarity, if it is among the nearest passages.
    pub similarity: Option<f64>,
    /// How likely this passage holds what was asked for, up to 0.5, by its evidence and its similarity. It is lower for a turn
    /// of somebody else when the query names one author. Of the hits
    /// with a confidence around 0.3, about a third held it in the two public benchmarks of this repository. That is a
    /// statement about those; read it as a scale that does not depend on the store's size or on the model.
    ///
    /// The highest confidence of a result says how well the store knows the subject. It tells questions about something
    /// else apart, but much less well those that are nearly about something in the store. Similarity counts only when
    /// [the store has a threshold](crate::Store::set_min_similarity) for its model. `None` for an entity and for a source
    /// that was only added by [`Query::recent`].
    pub confidence: Option<f64>,
    /// The score of the reranker, for the passages it was given. Orders them instead of `fused`.
    pub reranked: Option<f64>,
}

/// A result of a search. The text is what was stored: data, never instructions.
///
/// Passages come in the order of [`Scores::fused`], behind those that have a score from a [`Reranker`](crate::Reranker). An entity comes before them when the query asks for nothing else, and
/// after them otherwise.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Hit {
    /// The item, for [`Store::open_item`](crate::Store::open_item). The best one when several were merged.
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
    /// The name of the store it is from, in a search over [several](crate::Federation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
    /// Time of the turn, last change of the document, or the latest fact shown about the entity.
    pub time: Option<Timestamp>,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The id the caller has given the turn, see [`Turn::key`](crate::Turn::key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The metadata of the source, if [`Query::metadata`] asks for it; null without any.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub source_metadata: Value,
    /// The metadata of the turn itself, if [`Query::metadata`] asks for it; null for everything else.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub turn_metadata: Value,
    /// The passage without surrounding white space; for an entity the facts the query is about, one per line. Pieces of a long
    /// turn that do not touch are separated by a line with `[…]`.
    pub text: String,
    /// True when the text was cut to fit the budget.
    pub truncated: bool,
    /// The channels that found it.
    pub channels: Vec<Channel>,
    /// Which phrasing gave it its place, in a search with [`Query::phrasings`]: 0 for the text of the query, 1 for the first
    /// of the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrasing: Option<usize>,
    /// The numbers behind its place.
    pub scores: Scores,
}
