//! Python objects as arguments of the library.

use std::sync::Arc;
use std::time::Duration;

use memoryd::{
    Channel, ChannelWeights, Channels, ColumnWeights, Conversation, Document, Entity, Error,
    Filter, Fusion, Hint, Hit, ItemKind, Language, Mode, NeighborQuery, Object, Observation,
    Options, Origin, PassageSizes, PassageVector, Phrasing, Query, Redaction, Reference,
    RelationKind, RelationSpec, Rendering, Statistics, Timestamp, Tuning, Turn, WorkerOptions,
};
use pyo3::buffer::PyBuffer;
use pyo3::exceptions::{PyOverflowError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyMapping, PyString};
use serde_json::{Map, Value, json};

use crate::error::{exception, invalid};
use crate::redactor::PyRedactor;
use crate::time;

pub trait FromPython: Sized {
    /// `name` is the path of the argument or attribute, as in [`Error::InvalidInput`].
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self>;
}

/// The value of an attribute, given by its path. A wrong type is reported with the path.
fn get<T: FromPython>(object: &Bound<'_, PyAny>, path: &'static str) -> PyResult<T> {
    let py = object.py();
    let attribute = path.rsplit('.').next().unwrap_or(path);
    T::from_python(&object.getattr(attribute)?, path).map_err(|error| {
        if error.get_type(py).is(py.get_type::<PyTypeError>()) {
            PyTypeError::new_err(format!("{path}: {}", error.value(py)))
        } else {
            error
        }
    })
}

fn is(value: &Bound<'_, PyAny>, class: &str) -> PyResult<bool> {
    value.is_instance(&value.py().import("memoryd._types")?.getattr(class)?)
}

fn wrong_type(value: &Bound<'_, PyAny>, expected: &str) -> PyErr {
    match value.get_type().name() {
        Ok(name) => PyTypeError::new_err(format!("expected {expected}, got {name}")),
        Err(error) => error,
    }
}

fn expect(value: &Bound<'_, PyAny>, class: &str) -> PyResult<()> {
    if is(value, class)? {
        Ok(())
    } else {
        Err(wrong_type(value, class))
    }
}

macro_rules! extracted {
    ($($type:ty),*) => {$(
        impl FromPython for $type {
            fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
                value.extract().map_err(Into::into)
            }
        }
    )*};
}
extracted!(String, bool, f64);

macro_rules! whole {
    ($($type:ty),*) => {$(
        impl FromPython for $type {
            fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
                let py = value.py();
                value.extract().map_err(|error: PyErr| {
                    if error.is_instance_of::<PyOverflowError>(py) {
                        invalid(py, name, format!("{value} is negative or too large"))
                    } else {
                        error
                    }
                })
            }
        }
    )*};
}
whole!(usize, u64, u32);

/// Enumerations are strings in Python as they are in JSON.
macro_rules! named {
    ($($type:ty),*) => {$(
        impl FromPython for $type {
            fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
                let text = value.extract::<String>()?;
                serde_json::from_value(Value::String(text))
                    .map_err(|error| invalid(value.py(), name, error.to_string()))
            }
        }
    )*};
}
named!(Channel, ItemKind, Language, Mode, RelationKind, Statistics);

impl<T: FromPython> FromPython for Option<T> {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        if value.is_none() {
            Ok(None)
        } else {
            T::from_python(value, name).map(Some)
        }
    }
}

impl<T: FromPython> FromPython for Vec<T> {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        // A string is a sequence of strings too, but never meant as one.
        if value.is_instance_of::<PyString>() {
            return Err(wrong_type(value, "a sequence"));
        }
        value
            .try_iter()?
            .map(|item| T::from_python(&item?, name))
            .collect()
    }
}

/// A number of seconds.
impl FromPython for Duration {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        Self::try_from_secs_f64(value.extract()?)
            .map_err(|error| invalid(value.py(), name, error.to_string()))
    }
}

impl FromPython for Timestamp {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        time::from_python(value)
    }
}

impl FromPython for Reference {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        let text: String = value.extract()?;
        text.parse()
            .map_err(|error: Error| exception(value.py(), error))
    }
}

/// JSON data, by way of the `json` module, so that the same values are accepted and the same exceptions raised.
impl FromPython for Value {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        let py = value.py();
        let text: String = py
            .import("json")?
            .call_method1("dumps", (value,))?
            .extract()?;
        serde_json::from_str(&text).map_err(|error| invalid(py, name, error.to_string()))
    }
}

impl FromPython for Map<String, Value> {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        // The `json` module writes a `dict` only, and other mappings have to be made one.
        let mapping = value.cast::<PyMapping>()?;
        let fields = value.py().get_type::<PyDict>().call1((mapping,))?;
        match Value::from_python(&fields, name)? {
            Value::Object(fields) => Ok(fields),
            _ => Err(wrong_type(value, "a mapping")),
        }
    }
}

/// The numbers of a buffer, copied because the library takes ownership of vectors.
pub struct Vec32(pub Vec<f32>);

impl FromPython for Vec32 {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        let py = value.py();
        let buffer = PyBuffer::<f32>::get(value).map_err(|error| {
            PyTypeError::new_err(format!(
                "expected a buffer of 32-bit floats: {}",
                error.value(py)
            ))
        })?;
        if buffer.dimensions() != 1 {
            return Err(invalid(
                py,
                name,
                format!("must have one axis, not {}", buffer.dimensions()),
            ));
        }
        Ok(Self(buffer.to_vec(py)?))
    }
}

impl FromPython for Options {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Options")?;
        Ok(Self::default()
            .languages(get::<Vec<Language>>(value, "languages")?)
            .redaction(get(value, "redaction")?)
            .busy_timeout(get(value, "busy_timeout")?)
            .embed_hints(get(value, "embed_hints")?)
            .upgrade(get(value, "upgrade")?)
            .tuning(get(value, "tuning")?))
    }
}

impl FromPython for WorkerOptions {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "WorkerOptions")?;
        Ok(Self::default()
            .delay(get(value, "delay")?)
            .interval(get(value, "interval")?))
    }
}

impl FromPython for Redaction {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        if value.is_callable() {
            return Ok(Self::Custom(Arc::new(PyRedactor(value.clone().unbind()))));
        }
        match value.extract::<String>()?.as_str() {
            "default" => Ok(Self::Default),
            "off" => Ok(Self::Off),
            other => Err(invalid(
                value.py(),
                name,
                format!("{other:?} is neither \"default\" nor \"off\" nor a function"),
            )),
        }
    }
}

impl FromPython for Tuning {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Tuning")?;
        let mut tuning = Self::default();
        tuning.passages = get(value, "tuning.passages")?;
        tuning.columns = get(value, "tuning.columns")?;
        tuning.saturation = get(value, "tuning.saturation")?;
        tuning.length_penalty = get(value, "tuning.length_penalty")?;
        tuning.length_prior = get(value, "tuning.length_prior")?;
        tuning.common_matches = get(value, "tuning.common_matches")?;
        tuning.common_term_share = get(value, "tuning.common_term_share")?;
        tuning.max_query_terms = get(value, "tuning.max_query_terms")?;
        tuning.max_matches = get(value, "tuning.max_matches")?;
        tuning.min_prefix_chars = get(value, "tuning.min_prefix_chars")?;
        tuning.min_part_chars = get(value, "tuning.min_part_chars")?;
        tuning.prefix_weight = get(value, "tuning.prefix_weight")?;
        tuning.part_weight = get(value, "tuning.part_weight")?;
        tuning.min_collection = get(value, "tuning.min_collection")?;
        tuning.evidence_terms = get(value, "tuning.evidence_terms")?;
        tuning.ask_gate = get(value, "tuning.ask_gate")?;
        tuning.inject_gate = get(value, "tuning.inject_gate")?;
        tuning.inject_gate_short = get(value, "tuning.inject_gate_short")?;
        tuning.short_passage = get(value, "tuning.short_passage")?;
        tuning.inject_min_terms = get(value, "tuning.inject_min_terms")?;
        tuning.ask_similarity = get(value, "tuning.ask_similarity")?;
        tuning.inject_similarity = get(value, "tuning.inject_similarity")?;
        tuning.other_speakers = get(value, "tuning.other_speakers")?;
        tuning.candidates = get(value, "tuning.candidates")?;
        tuning.candidates_per_source = get(value, "tuning.candidates_per_source")?;
        tuning.graph_edges = get(value, "tuning.graph_edges")?;
        Ok(tuning)
    }
}

impl FromPython for PassageSizes {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "PassageSizes")?;
        Ok(Self {
            tail: get(value, "tuning.passages.tail")?,
            target_min: get(value, "tuning.passages.target_min")?,
            target_max: get(value, "tuning.passages.target_max")?,
            max: get(value, "tuning.passages.max")?,
        })
    }
}

impl FromPython for ColumnWeights {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "ColumnWeights")?;
        Ok(Self {
            title: get(value, "tuning.columns.title")?,
            heading: get(value, "tuning.columns.heading")?,
            body: get(value, "tuning.columns.body")?,
            exact: get(value, "tuning.columns.exact")?,
            author: get(value, "tuning.columns.author")?,
            hints: get(value, "tuning.columns.hints")?,
        })
    }
}

impl FromPython for Document {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Document")?;
        let mut document = Self::new(
            get::<String>(value, "document.id")?,
            get::<String>(value, "document.text")?,
        );
        document.title = get(value, "document.title")?;
        document.collection = get(value, "document.collection")?;
        document.time = get(value, "document.time")?;
        document.metadata = get(value, "document.metadata")?;
        Ok(document)
    }
}

/// A string stands for a conversation with that id.
impl FromPython for Conversation {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        if let Ok(id) = value.extract::<String>() {
            return Ok(id.into());
        }
        expect(value, "Conversation")?;
        let mut conversation = Self::new(get::<String>(value, "conversation.id")?);
        conversation.title = get(value, "conversation.title")?;
        conversation.collection = get(value, "conversation.collection")?;
        conversation.metadata = get(value, "conversation.metadata")?;
        Ok(conversation)
    }
}

impl FromPython for Turn {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Turn")?;
        let mut turn = Self::new(
            get::<String>(value, "turn.role")?,
            get::<String>(value, "turn.text")?,
        );
        turn.author = get(value, "turn.author")?;
        turn.time = get(value, "turn.time")?;
        turn.metadata = get(value, "turn.metadata")?;
        turn.key = get(value, "turn.key")?;
        Ok(turn)
    }
}

impl FromPython for Filter {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Filter")?;
        Ok(Self {
            kinds: get(value, "filter.kinds")?,
            collections: get(value, "filter.collections")?,
            collection_prefixes: get(value, "filter.collection_prefixes")?,
            metadata: get(value, "filter.metadata")?,
            after: get(value, "filter.after")?,
            before: get(value, "filter.before")?,
            exclude_sources: get(value, "filter.exclude_sources")?,
        })
    }
}

impl FromPython for Channels {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Channels")?;
        Ok(Self {
            lexical: get(value, "query.channels.lexical")?,
            dense: get(value, "query.channels.dense")?,
            graph: get(value, "query.channels.graph")?,
            recency: get(value, "query.channels.recency")?,
            dates: get(value, "query.channels.dates")?,
            neighbours: get(value, "query.channels.neighbours")?,
        })
    }
}

impl FromPython for ChannelWeights {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "ChannelWeights")?;
        Ok(Self {
            lexical: get(value, "query.fusion.weights.lexical")?,
            dense: get(value, "query.fusion.weights.dense")?,
            graph: get(value, "query.fusion.weights.graph")?,
            recency: get(value, "query.fusion.weights.recency")?,
            dates: get(value, "query.fusion.weights.dates")?,
            neighbours: get(value, "query.fusion.weights.neighbours")?,
        })
    }
}

impl FromPython for Fusion {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        let fusion = if is(value, "RrfFusion")? {
            Self::rrf().k(get(value, "query.fusion.k")?)
        } else if is(value, "WeightedFusion")? {
            Self::weighted()
        } else {
            return Err(wrong_type(value, "RrfFusion or WeightedFusion"));
        };
        Ok(fusion.weights(get(value, "query.fusion.weights")?))
    }
}

/// A string stands for a query with that text.
impl FromPython for Query {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        if let Ok(text) = value.extract::<String>() {
            return Ok(text.into());
        }
        expect(value, "Query")?;
        let mut query = Self::new(get::<String>(value, "query.text")?);
        query.vector = get::<Option<Vec32>>(value, "query.vector")?.map(|vector| vector.0);
        query.phrasings = get(value, "query.phrasings")?;
        query.mode = get(value, "query.mode")?;
        query.budget = get(value, "query.budget")?;
        query.limit = get(value, "query.limit")?;
        query.per_source = get(value, "query.per_source")?;
        query.filter = get(value, "query.filter")?;
        query.recent = get(value, "query.recent")?;
        query.recent_collections = get(value, "query.recent_collections")?;
        query.metadata = get(value, "query.metadata")?;
        query.channels = get(value, "query.channels")?;
        query.fusion = get(value, "query.fusion")?;
        query.min_evidence = get(value, "query.min_evidence")?;
        query.min_similarity = get(value, "query.min_similarity")?;
        query.min_confidence = get(value, "query.min_confidence")?;
        query.now = get(value, "query.now")?;
        Ok(query)
    }
}

impl FromPython for Phrasing {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        if let Ok(text) = value.extract::<String>() {
            return Ok(text.into());
        }
        expect(value, "Phrasing")?;
        let mut phrasing = Self::new(get::<String>(value, "query.phrasings.text")?);
        let vector = get::<Option<Vec32>>(value, "query.phrasings.vector")?;
        phrasing.vector = vector.map(|vector| vector.0);
        Ok(phrasing)
    }
}

impl FromPython for PassageVector {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "PassageVector")?;
        let vector = get::<Vec32>(value, "vector.vector")?.0;
        Ok(Self::new(get(value, "vector.reference")?, vector).part(get(value, "vector.part")?))
    }
}

impl FromPython for Entity {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Entity")?;
        let mut entity = Self::new(
            get::<String>(value, "entity.id")?,
            get::<String>(value, "entity.name")?,
        );
        entity.kind = get(value, "entity.kind")?;
        entity.aliases = get(value, "entity.aliases")?;
        entity.attrs = get(value, "entity.attrs")?;
        Ok(entity)
    }
}

impl FromPython for Object {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        if is(value, "EntityObject")? {
            get(value, "observation.object.id").map(Self::Entity)
        } else if is(value, "ValueObject")? {
            get(value, "observation.object.value").map(Self::Value)
        } else {
            Err(wrong_type(value, "EntityObject or ValueObject"))
        }
    }
}

impl FromPython for Origin {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        if is(value, "ItemOrigin")? {
            get(value, "reference").map(Self::Item)
        } else if is(value, "SourceOrigin")? {
            get(value, "id").map(Self::Source)
        } else {
            Err(wrong_type(value, "ItemOrigin or SourceOrigin"))
        }
    }
}

impl FromPython for Hint {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Hint")?;
        let text = get::<String>(value, "hint.text")?;
        Ok(Self::new(get(value, "hint.target")?, text))
    }
}

impl FromPython for Observation {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Observation")?;
        let mut observation = Self::new(
            get::<String>(value, "observation.subject")?,
            get::<String>(value, "observation.relation")?,
            get(value, "observation.object")?,
        );
        observation.at = get(value, "observation.at")?;
        observation.weight = get(value, "observation.weight")?;
        observation.source = get(value, "observation.source")?;
        Ok(observation)
    }
}

impl FromPython for RelationSpec {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "RelationSpec")?;
        let mut spec = Self::state(get::<String>(value, "relation.name")?);
        spec.kind = get(value, "relation.kind")?;
        spec.half_life_days = get(value, "relation.half_life_days")?;
        Ok(spec)
    }
}

impl FromPython for NeighborQuery {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "NeighborQuery")?;
        Ok(Self {
            relation: get(value, "query.relation")?,
            at: get(value, "query.at")?,
            limit: get(value, "query.limit")?,
        })
    }
}

impl FromPython for Rendering {
    fn from_python(value: &Bound<'_, PyAny>, _: &'static str) -> PyResult<Self> {
        expect(value, "Rendering")?;
        Ok(Self {
            budget: get(value, "rendering.budget")?,
            references: get(value, "rendering.references")?,
        })
    }
}

/// Only the library can make a hit, so it is read from its JSON.
impl FromPython for Hit {
    fn from_python(value: &Bound<'_, PyAny>, name: &'static str) -> PyResult<Self> {
        expect(value, "Hit")?;
        let scores = value.getattr("scores")?;
        expect(&scores, "Scores")?;
        let hit = json!({
            "reference": get::<Reference>(value, "hits.reference")?,
            "merged": get::<Vec<Reference>>(value, "hits.merged")?,
            "kind": get::<ItemKind>(value, "hits.kind")?,
            "source": get::<Option<String>>(value, "hits.source")?,
            "title": get::<Option<String>>(value, "hits.title")?,
            "heading": get::<Option<String>>(value, "hits.heading")?,
            "collection": get::<Option<String>>(value, "hits.collection")?,
            "store": get::<Option<String>>(value, "hits.store")?,
            "time": get::<Option<Timestamp>>(value, "hits.time")?,
            "role": get::<Option<String>>(value, "hits.role")?,
            "author": get::<Option<String>>(value, "hits.author")?,
            "key": get::<Option<String>>(value, "hits.key")?,
            "source_metadata": get::<Value>(value, "hits.source_metadata")?,
            "turn_metadata": get::<Value>(value, "hits.turn_metadata")?,
            "text": get::<String>(value, "hits.text")?,
            "truncated": get::<bool>(value, "hits.truncated")?,
            "channels": get::<Vec<Channel>>(value, "hits.channels")?,
            "phrasing": get::<Option<usize>>(value, "hits.phrasing")?,
            "scores": {
                "fused": get::<f64>(&scores, "hits.scores.fused")?,
                "evidence": get::<Option<f64>>(&scores, "hits.scores.evidence")?,
                "similarity": get::<Option<f64>>(&scores, "hits.scores.similarity")?,
                "confidence": get::<Option<f64>>(&scores, "hits.scores.confidence")?,
                "reranked": get::<Option<f64>>(&scores, "hits.scores.reranked")?,
            },
        });
        serde_json::from_value(hit).map_err(|error| invalid(value.py(), name, error.to_string()))
    }
}
