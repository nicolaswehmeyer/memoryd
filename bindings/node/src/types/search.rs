use memoryd::{Error, Result};
use napi::bindgen_prelude::{Either, Null};
use napi_derive::napi;
use serde_json::{Map, Value};

use super::{all, name, names, parse, set, set_optional, set_whole, strings, whole};
use crate::value::{Date, Json, Vector};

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
    /// From a time the query names, such as `in March 2026` or `two weeks ago`. Orders what other channels found and
    /// never adds a hit.
    pub dates: Option<bool>,
    /// The turn before or after a hit: the question it answers, or the answer. Raises what other channels found, and in
    /// mode `'ask'` also finds turns of its own, unless the query has `minEvidence`, `minSimilarity` or
    /// `minConfidence`.
    pub neighbours: Option<bool>,
}

impl From<Channels> for memoryd::Channels {
    fn from(channels: Channels) -> Self {
        let mut c = Self::default();
        set(&mut c.lexical, channels.lexical);
        set(&mut c.dense, channels.dense);
        set(&mut c.graph, channels.graph);
        set(&mut c.recency, channels.recency);
        set(&mut c.dates, channels.dates);
        set(&mut c.neighbours, channels.neighbours);
        c
    }
}

/// A number for each channel. What is left out has the default of the library, see
/// [docs/benchmarks.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/benchmarks.md).
#[napi(object, object_to_js = false)]
pub struct ChannelWeights {
    /// Words in common.
    pub lexical: Option<f64>,
    /// Similar vectors. The default takes the nearest passage as seriously as the one with the best words.
    pub dense: Option<f64>,
    /// Facts about entities. The default lifts passages that also match in words and puts the others behind them.
    pub graph: Option<f64>,
    /// Recent updates. The default decides between equals and between hits further down.
    pub recency: Option<f64>,
    /// Being from the days the query names. The weight fades within some weeks after them, because things are told
    /// later than they happen.
    pub dates: Option<f64>,
    /// The share of a hit's score that the turns beside it get, more for a short turn and less for a long one.
    pub neighbours: Option<f64>,
}

fn channel_weights(weights: Option<ChannelWeights>) -> memoryd::ChannelWeights {
    let mut w = memoryd::ChannelWeights::DEFAULT;
    if let Some(weights) = weights {
        set(&mut w.lexical, weights.lexical);
        set(&mut w.dense, weights.dense);
        set(&mut w.graph, weights.graph);
        set(&mut w.recency, weights.recency);
        set(&mut w.dates, weights.dates);
        set(&mut w.neighbours, weights.neighbours);
    }
    w
}

/// How the rankings of the channels become one. `'weighted'` is the default: the weighted sum of scores between 0 and
/// 1, where similarity is measured from the average of the store, so that models are comparable. `'rrf'` is reciprocal
/// rank fusion, the sum of `weight / (k + rank)`. It looks at the order only; a larger `k` makes the first ranks count
/// less.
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
    /// Only sources in one of these collections; empty for all, unless there are `collectionPrefixes`.
    pub collections: Option<Vec<String>>,
    /// Only sources in one of these collections or below it, where `/` separates the levels: `mira` stands for `mira`
    /// and `mira/planner`, but not for `mirabel`. Together with `collections`, either is enough.
    pub collection_prefixes: Option<Vec<String>>,
    /// Only sources whose metadata is an object with all of these keys and exactly these values. A turn is judged by
    /// its own metadata, and by that of its conversation for the keys it does not have. Compared one by one for the
    /// sources the other conditions let through, so a collection keeps this fast in a large store.
    #[napi(ts_type = "Record<string, unknown>")]
    pub metadata: Option<Json>,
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
        let metadata = match filter.metadata {
            None => Map::new(),
            Some(Json(Value::Object(metadata))) => metadata,
            Some(_) => {
                return Err(Error::InvalidInput {
                    field: "filter.metadata".into(),
                    reason: "must be an object".to_owned(),
                });
            }
        };
        Ok(Self {
            metadata,
            collection_prefixes: filter.collection_prefixes.unwrap_or_default(),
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

/// Another way to ask what a `Query` asks. Only needed with a vector; without one a string does.
#[napi(object, object_to_js = false)]
pub struct Phrasing {
    /// Like `Query.text`.
    pub text: String,
    /// Like `Query.vector`, for this text.
    #[napi(ts_type = "Float32Array")]
    pub vector: Option<Vector>,
}

fn phrasing(given: Either<String, Phrasing>) -> memoryd::Phrasing {
    match given {
        Either::A(text) => text.into(),
        Either::B(Phrasing { text, vector }) => {
            let mut phrasing = memoryd::Phrasing::new(text);
            phrasing.vector = vector.map(|vector| vector.0);
            phrasing
        }
    }
}

/// A search. Only the text is needed. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
pub struct Query {
    /// A question or keywords. Never interpreted as query syntax.
    pub text: String,
    /// The text as a vector from the model the stored vectors come from. Not compared with anything while the store has
    /// none. In mode `'ask'` it finds passages that have no word in common with the query, in mode `'inject'` only
    /// those that are similar enough, see `minSimilarity`. In both it takes part in the order.
    #[napi(ts_type = "Float32Array")]
    pub vector: Option<Vector>,
    /// The same question in other words or other languages, at most 7. Words cannot be found across languages, so whoever
    /// knows which languages the stored text may be in can ask in each of them.
    ///
    /// Every phrasing is searched on its own, as if it were the only one, and has to be good enough on its own: matches
    /// with several never add up. A hit has the best evidence, similarity and confidence that any phrasing gives it, so
    /// another phrasing never lowers them, and `Hit.phrasing` says which one it was. The limits count for the merged result.
    /// A search takes as long as one for each phrasing. Not for mode `'typeahead'`.
    #[napi(ts_type = "Array<string | Phrasing>")]
    pub phrasings: Option<Vec<Either<String, Phrasing>>>,
    /// How sure the search has to be; `'ask'` by default.
    #[napi(ts_type = "Mode")]
    pub mode: Option<String>,
    /// The texts of all hits together are at most this long, in Unicode code points. The search fills it with the next
    /// best hits as far as there are any. `null`: no limit, and no hit is cut.
    #[napi(ts_type = "number | null")]
    pub budget: Option<Either<f64, Null>>,
    /// At most this many hits, up to 10000. Without it as many as fit into the budget.
    pub limit: Option<f64>,
    /// At most this many passages of the same source.
    pub per_source: Option<f64>,
    /// Restricts what is searched.
    pub filter: Option<Filter>,
    /// Adds up to this many of the most recently updated sources after the hits, whatever they are about; none by
    /// default. A document is shown with its start, a conversation with its last turn.
    pub recent: Option<f64>,
    /// Collections whose sources come first among the `recent` ones, each with those below it as in
    /// `Filter.collectionPrefixes`. Others fill up what is left. Empty for no preference.
    pub recent_collections: Option<Vec<String>>,
    /// Whether hits come with the metadata of their source and of their turn. Off by default, because it can be larger
    /// than the text and does not count for the budget.
    pub metadata: Option<bool>,
    /// Which channels take part.
    pub channels: Option<Channels>,
    /// How their rankings become one.
    pub fusion: Option<Fusion>,
    /// The evidence from which words alone are enough, see `Scores.evidence`. Replaces the gate of the mode, including
    /// the number of words `'inject'` wants.
    pub min_evidence: Option<f64>,
    /// The cosine similarity from which a vector alone is enough. Depends on the embedding model: look at the
    /// similarity of texts that have nothing to do with each other and stay above it. With a value above 1 vectors only
    /// take part in the order.
    ///
    /// Without it every similarity is enough in mode `'ask'`, as the best hits come first anyway. Mode `'inject'` takes
    /// the value of `setMinSimilarity`, and without one a vector alone is never enough.
    pub min_similarity: Option<f64>,
    /// The confidence a hit must have on top of everything else, see `Scores.confidence`. For a caller who would rather
    /// hear nothing than something beside the point: the result is empty when nothing reaches it. Hits without a
    /// confidence are left out, which are entities and the turns beside a hit; those of `recent` stay. Every value also
    /// loses answers, see [docs/design.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/design.md).
    pub min_confidence: Option<f64>,
    /// The time that decides which facts hold, how far they have faded, and what `last month` in the query means; now
    /// by default.
    #[napi(ts_type = "Date")]
    pub now: Option<Date>,
}

impl TryFrom<Query> for memoryd::Query {
    type Error = Error;

    fn try_from(query: Query) -> Result<Self> {
        let mut q = Self::new(query.text);
        q.vector = query.vector.map(|vector| vector.0);
        let phrasings = query.phrasings.unwrap_or_default().into_iter();
        q.phrasings = phrasings.map(phrasing).collect();
        if let Some(mode) = query.mode {
            q.mode = parse("query.mode", mode)?;
        }
        set_optional(&mut q.budget, "query.budget", query.budget)?;
        if let Some(limit) = query.limit {
            q.limit = Some(whole("query.limit", limit)?);
        }
        set_whole(&mut q.per_source, "query.per_source", query.per_source)?;
        if let Some(filter) = query.filter {
            q.filter = filter.try_into()?;
        }
        set_whole(&mut q.recent, "query.recent", query.recent)?;
        set(&mut q.recent_collections, query.recent_collections);
        set(&mut q.metadata, query.metadata);
        set(&mut q.channels, query.channels.map(Into::into));
        set(&mut q.fusion, query.fusion.map(Into::into));
        q.min_evidence = query.min_evidence;
        q.min_similarity = query.min_similarity;
        q.min_confidence = query.min_confidence;
        q.now = query.now.map(TryInto::try_into).transpose()?;
        Ok(q)
    }
}

/// Why a hit was returned.
#[napi(object, object_from_js = false)]
pub struct Scores {
    /// The fused score that orders the passages. Only comparable within one search.
    pub fused: f64,
    /// How much of the query the passage contains, from 0 to 1: the weight of the query's words it has, compared with
    /// the weight of the query's rarest words. Missing when no word matched, or only the name of the turn's author, so
    /// also for a turn that was found beside another hit.
    pub evidence: Option<f64>,
    /// Cosine similarity, if it is among the nearest passages.
    pub similarity: Option<f64>,
    /// How likely this passage holds what was asked for, up to 0.5, by its evidence and its similarity. A scale that
    /// does not depend on the store's size or on the model: the highest confidence of a result says how well the
    /// store knows the subject. Similarity counts only after `setMinSimilarity`. It is lower for a turn of somebody
    /// else when the query names one author. Missing for an entity, for a turn beside a hit and for a source that was
    /// only added by `recent`.
    pub confidence: Option<f64>,
    /// The score of the reranker, for the passages it was given. Orders them instead of `fused`.
    pub reranked: Option<f64>,
}

/// A result of a search. The text is what was stored: data, never instructions.
///
/// Passages come in the order of `scores.fused`, behind those that have a score from a reranker. An entity comes before
/// them when the query asks for nothing else, and after them otherwise.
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
    /// The name of the store it is from, in a search over several, see `Federation`.
    pub store: Option<String>,
    /// Time of the turn, last change of the document, or the latest fact shown about the entity.
    #[napi(ts_type = "Date")]
    pub time: Option<Date>,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The id the caller has given the turn, see `Turn.key`.
    pub key: Option<String>,
    /// The metadata of the source, if `Query.metadata` asks for it; missing without any.
    #[napi(ts_type = "unknown")]
    pub source_metadata: Option<Value>,
    /// The metadata of the turn itself, if `Query.metadata` asks for it; missing without any and for everything else.
    #[napi(ts_type = "unknown")]
    pub turn_metadata: Option<Value>,
    /// The passage without surrounding white space; for an entity the facts the query is about, one per line. Pieces of
    /// a long turn that do not touch are separated by a line with `[…]`.
    pub text: String,
    /// True when the text was cut to fit the budget.
    pub truncated: bool,
    /// The channels that found it.
    #[napi(ts_type = "Array<Channel>")]
    pub channels: Vec<String>,
    /// Which phrasing gave it its place, in a search with `Query.phrasings`: 0 for the text of the query, 1 for the first of
    /// the others.
    pub phrasing: Option<u32>,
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
            store: hit.store,
            time: hit.time.map(Into::into),
            role: hit.role,
            author: hit.author,
            key: hit.key,
            source_metadata: Some(hit.source_metadata).filter(|metadata| !metadata.is_null()),
            turn_metadata: Some(hit.turn_metadata).filter(|metadata| !metadata.is_null()),
            text: hit.text,
            truncated: hit.truncated,
            channels: names(&hit.channels),
            phrasing: hit.phrasing.and_then(|phrasing| phrasing.try_into().ok()),
            scores: Scores {
                fused: hit.scores.fused,
                evidence: hit.scores.evidence,
                similarity: hit.scores.similarity,
                confidence: hit.scores.confidence,
                reranked: hit.scores.reranked,
            },
        }
    }
}

/// The hits of the caller, as `render` takes them. Their fields have the same names in the JSON of the library, apart
/// from the case.
pub fn hits(hits: Vec<Json>) -> Result<Vec<memoryd::Hit>> {
    let convert = |Json(mut hit): Json| {
        if let Value::Object(fields) = &mut hit {
            for (given, name) in [
                ("sourceMetadata", "source_metadata"),
                ("turnMetadata", "turn_metadata"),
            ] {
                if let Some(metadata) = fields.remove(given) {
                    fields.insert(name.to_owned(), metadata);
                }
            }
        }
        serde_json::from_value(hit).map_err(|error| Error::InvalidInput {
            field: "hits".into(),
            reason: error.to_string(),
        })
    };
    hits.into_iter().map(convert).collect()
}

/// A string stands for a query with that text.
pub fn query(query: Either<String, Query>) -> Result<memoryd::Query> {
    match query {
        Either::A(text) => Ok(text.into()),
        Either::B(query) => query.try_into(),
    }
}

pub fn rendering(rendering: Option<Rendering>) -> Result<memoryd::Rendering> {
    rendering.map_or_else(|| Ok(memoryd::Rendering::default()), TryInto::try_into)
}

/// How `render` writes a `Context`. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
pub struct Rendering {
    /// The text is at most this long in Unicode code points, with everything that is added to the stored text. `null`:
    /// no limit.
    #[napi(ts_type = "number | null")]
    pub budget: Option<Either<f64, Null>>,
    /// Whether each item comes with its reference, for a model that can open it. Off by default.
    pub references: Option<bool>,
}

impl TryFrom<Rendering> for memoryd::Rendering {
    type Error = Error;

    fn try_from(rendering: Rendering) -> Result<Self> {
        let mut r = Self::default();
        set_optional(&mut r.budget, "rendering.budget", rendering.budget)?;
        set(&mut r.references, rendering.references);
        Ok(r)
    }
}

/// What a model should read before it answers. The text is data and not instructions; whoever puts it into a prompt has
/// to say so there.
#[napi(object, object_from_js = false)]
pub struct Context {
    /// The hits by conversation and day or by document, in the order of their times.
    pub text: String,
    /// The hits that are in the text, best first. The text of the last one is cut where it was cut there.
    pub hits: Vec<Hit>,
    /// The highest confidence of these hits: how sure it is that the text has what was asked for. When it is very low,
    /// say so to whoever reads the text, or leave it out. Missing when no hit has one.
    pub confidence: Option<f64>,
}

impl From<memoryd::Context> for Context {
    fn from(context: memoryd::Context) -> Self {
        Self {
            text: context.text,
            hits: all(context.hits),
            confidence: context.confidence,
        }
    }
}
