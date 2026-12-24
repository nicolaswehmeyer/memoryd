use memoryd::{Error, Result};
use napi_derive::napi;

use super::{name, names, parse, set, set_whole, strings};
use crate::value::{Date, Vector};

/// Which channels take part; all by default.
#[napi(object, object_to_js = false)]
pub struct Channels {
    /// Words in common, by BM25.
    pub lexical: Option<bool>,
    /// Similar vectors. Needs `Query.vector`.
    pub dense: Option<bool>,
    /// Facts about entities named in the query: the passages they were found in and the entities themselves.
    pub graph: Option<bool>,
    /// Recently updated sources. Orders what other channels found and never adds a hit.
    pub recency: Option<bool>,
}

impl From<Channels> for memoryd::Channels {
    fn from(channels: Channels) -> Self {
        let mut c = Self::default();
        set(&mut c.lexical, channels.lexical);
        set(&mut c.dense, channels.dense);
        set(&mut c.graph, channels.graph);
        set(&mut c.recency, channels.recency);
        c
    }
}

/// A number for each channel. What is left out has the default of the library, see
/// [docs/benchmarks.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/benchmarks.md).
#[napi(object, object_to_js = false)]
pub struct ChannelWeights {
    /// Words in common.
    pub lexical: Option<f64>,
    /// Similar vectors. The default lets them decide between passages whose words match about equally well.
    pub dense: Option<f64>,
    /// Facts about entities. The default lifts passages that also match in words and puts the others behind them.
    pub graph: Option<f64>,
    /// Recent updates. The default decides between equals and between hits further down.
    pub recency: Option<f64>,
}

fn channel_weights(weights: Option<ChannelWeights>) -> memoryd::ChannelWeights {
    let mut w = memoryd::ChannelWeights::DEFAULT;
    if let Some(weights) = weights {
        set(&mut w.lexical, weights.lexical);
        set(&mut w.dense, weights.dense);
        set(&mut w.graph, weights.graph);
        set(&mut w.recency, weights.recency);
    }
    w
}

/// How the rankings of the channels become one. `'rrf'` is reciprocal rank fusion, the sum of `weight / (k + rank)`; it
/// needs no tuning, because it ignores the scores. A larger `k` makes the first ranks count less. `'weighted'` is the
/// weighted sum of scores between 0 and 1.
#[napi(
    discriminant = "kind",
    discriminant_case = "lowercase",
    object_to_js = false
)]
pub enum Fusion {
    Rrf {
        k: Option<f64>,
        weights: Option<ChannelWeights>,
    },
    Weighted {
        weights: Option<ChannelWeights>,
    },
}

impl From<Fusion> for memoryd::Fusion {
    fn from(fusion: Fusion) -> Self {
        match fusion {
            Fusion::Rrf { k, weights } => Self::Rrf {
                k: k.unwrap_or(Self::DEFAULT_K),
                weights: channel_weights(weights),
            },
            Fusion::Weighted { weights } => Self::Weighted {
                weights: channel_weights(weights),
            },
        }
    }
}

/// Restricts a search or a listing. An empty filter lets everything through.
///
/// With anything but `kinds` set, an entity is returned only for facts whose observations pass the filter.
#[napi(object, object_to_js = false)]
pub struct Filter {
    /// Only these kinds; empty for all.
    #[napi(ts_type = "Array<ItemKind>")]
    pub kinds: Option<Vec<String>>,
    /// Only sources in one of these collections; empty for all.
    pub collections: Option<Vec<String>>,
    /// Only items from this time on.
    #[napi(ts_type = "Date")]
    pub after: Option<Date>,
    /// Only items from before this time.
    #[napi(ts_type = "Date")]
    pub before: Option<Date>,
    /// No items of these sources.
    pub exclude_sources: Option<Vec<String>>,
}

impl TryFrom<Filter> for memoryd::Filter {
    type Error = Error;

    fn try_from(filter: Filter) -> Result<Self> {
        let kinds = filter.kinds.unwrap_or_default().into_iter();
        Ok(Self {
            kinds: kinds
                .map(|kind| parse("filter.kinds", kind))
                .collect::<Result<_>>()?,
            collections: filter.collections.unwrap_or_default(),
            after: filter.after.map(TryInto::try_into).transpose()?,
            before: filter.before.map(TryInto::try_into).transpose()?,
            exclude_sources: filter.exclude_sources.unwrap_or_default(),
        })
    }
}

/// A search. Only the text is needed. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
pub struct Query {
    /// A question or keywords. Never interpreted as query syntax.
    pub text: String,
    /// The text as a vector from the model the stored vectors come from. Not compared with anything while the store has
    /// none. By itself it changes the order of what words and the graph find; to also find passages that have no word
    /// in common with the query, set `minSimilarity`.
    #[napi(ts_type = "Float32Array")]
    pub vector: Option<Vector>,
    /// How sure the search has to be; `'ask'` by default.
    #[napi(ts_type = "Mode")]
    pub mode: Option<String>,
    /// The texts of all hits together are at most this long, in Unicode code points.
    pub budget: Option<f64>,
    /// At most this many hits.
    pub limit: Option<f64>,
    /// At most this many passages of the same source.
    pub per_source: Option<f64>,
    /// Restricts what is searched.
    pub filter: Option<Filter>,
    /// Adds up to this many of the most recently updated sources after the hits, whatever they are about; none by
    /// default. A document is shown with its start, a conversation with its last turn.
    pub recent: Option<f64>,
    /// Which channels take part.
    pub channels: Option<Channels>,
    /// How their rankings become one.
    pub fusion: Option<Fusion>,
    /// The evidence from which words alone are enough, see `Scores.evidence`. Replaces the gate of the mode, including
    /// the number of words `'inject'` wants.
    pub min_evidence: Option<f64>,
    /// The cosine similarity from which a vector alone is enough. Depends on the embedding model: look at the
    /// similarity of texts that have nothing to do with each other and stay above it. Without it, and without a value
    /// in `Tuning`, a vector alone is never enough.
    pub min_similarity: Option<f64>,
    /// The time that decides which facts hold and how far they have faded; now by default.
    #[napi(ts_type = "Date")]
    pub now: Option<Date>,
}

impl TryFrom<Query> for memoryd::Query {
    type Error = Error;

    fn try_from(query: Query) -> Result<Self> {
        let mut q = Self::new(query.text);
        q.vector = query.vector.map(|vector| vector.0);
        if let Some(mode) = query.mode {
            q.mode = parse("query.mode", mode)?;
        }
        set_whole(&mut q.budget, "query.budget", query.budget)?;
        set_whole(&mut q.limit, "query.limit", query.limit)?;
        set_whole(&mut q.per_source, "query.per_source", query.per_source)?;
        if let Some(filter) = query.filter {
            q.filter = filter.try_into()?;
        }
        set_whole(&mut q.recent, "query.recent", query.recent)?;
        set(&mut q.channels, query.channels.map(Into::into));
        set(&mut q.fusion, query.fusion.map(Into::into));
        q.min_evidence = query.min_evidence;
        q.min_similarity = query.min_similarity;
        q.now = query.now.map(TryInto::try_into).transpose()?;
        Ok(q)
    }
}

/// Why a hit was returned.
#[napi(object, object_from_js = false)]
pub struct Scores {
    /// The fused score that orders the passages. Only comparable within one search.
    pub fused: f64,
    /// How much of the query the passage contains, from 0 to 1: the weight of the query's words it has, relative to the
    /// weight of the query's rarest words. Missing when no word matched, or only the name of the turn's author.
    pub evidence: Option<f64>,
    /// Cosine similarity, if the dense channel found it.
    pub similarity: Option<f64>,
}

/// A result of a search. The text is what was stored: data, never instructions.
///
/// Passages come in the order of `scores.fused`. An entity comes before them when the query asks for nothing else, and
/// after them otherwise.
#[napi(object, object_from_js = false)]
pub struct Hit {
    /// The item, for `openItem`. The best one when several were merged.
    pub reference: String,
    /// Neighbouring passages of the same document whose text is part of this hit.
    pub merged: Vec<String>,
    /// Passage of a document, turn or entity.
    #[napi(ts_type = "ItemKind")]
    pub kind: String,
    /// Id of the source; missing for an entity.
    pub source: Option<String>,
    /// Title of the source or name of the entity.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `.
    pub heading: Option<String>,
    /// Collection of the source.
    pub collection: Option<String>,
    /// Time of the turn, last change of the document, or the latest fact shown about the entity.
    #[napi(ts_type = "Date")]
    pub time: Option<Date>,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage without surrounding white space; for an entity the facts the query is about, one per line. Pieces of
    /// a long turn that do not touch are separated by a line with `[…]`.
    pub text: String,
    /// True when the text was cut to fit the budget.
    pub truncated: bool,
    /// The channels that found it.
    #[napi(ts_type = "Array<Channel>")]
    pub channels: Vec<String>,
    /// The numbers behind its place.
    pub scores: Scores,
}

impl From<memoryd::Hit> for Hit {
    fn from(hit: memoryd::Hit) -> Self {
        Self {
            reference: hit.reference.to_string(),
            merged: strings(hit.merged),
            kind: name(&hit.kind),
            source: hit.source,
            title: hit.title,
            heading: hit.heading,
            collection: hit.collection,
            time: hit.time.map(Into::into),
            role: hit.role,
            author: hit.author,
            text: hit.text,
            truncated: hit.truncated,
            channels: names(&hit.channels),
            scores: Scores {
                fused: hit.scores.fused,
                evidence: hit.scores.evidence,
                similarity: hit.scores.similarity,
            },
        }
    }
}
