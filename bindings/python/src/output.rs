//! Results of the library as the dataclasses of `memoryd._types`.

use memoryd::{
    Channel, CollectionInfo, Context, Deleted, DetectedLanguage, Document, Edge, EntityInfo,
    EntityItem, HistoryEntry, Hit, Item, ItemKind, Language, Mention, Object, Observation,
    Observed, Origin, Passage, PassageItem, PassageSizes, PendingHint, PendingVector, Reference,
    RelationKind, RelationSpec, Scores, SourceInfo, SourceKind, Stats, Stored, StoredTurn,
    Timestamp, TurnItem, WorkerStatus,
};
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::PyNotImplementedError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use serde_json::Value;

use crate::time;

type Converted<'py> = PyResult<Bound<'py, PyAny>>;

pub trait ToPython {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py>;
}

fn new<'py>(py: Python<'py>, class: &str, fields: &[(&str, &dyn ToPython)]) -> Converted<'py> {
    let arguments = PyDict::new(py);
    for (name, value) in fields {
        arguments.set_item(name, value.to_python(py)?)?;
    }
    py.import("memoryd._types")?
        .getattr(class)?
        .call((), Some(&arguments))
}

/// The enumerations of the library can grow, but it is built together with this package.
fn unknown_variant() -> PyErr {
    PyNotImplementedError::new_err("the library has a variant this package was not adapted to")
}

macro_rules! plain {
    ($($type:ty),*) => {$(
        impl ToPython for $type {
            fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
                self.into_bound_py_any(py)
            }
        }
    )*};
}
plain!(String, bool, f64, usize, u64, u32);

/// What a call without a result returns.
impl ToPython for () {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        Ok(py.None().into_bound(py))
    }
}

/// Enumerations are strings in Python as they are in JSON.
macro_rules! named {
    ($($type:ty),*) => {$(
        impl ToPython for $type {
            fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
                serde_json::to_value(self).unwrap_or_default().to_python(py)
            }
        }
    )*};
}
named!(SourceKind, ItemKind, Channel, RelationKind, Language);

/// A struct and the dataclass of the same name have the same fields.
macro_rules! dataclass {
    ($($type:ident { $($field:ident),* })*) => {$(
        impl ToPython for $type {
            fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
                new(py, stringify!($type), &[$((stringify!($field), &self.$field)),*])
            }
        }
    )*};
}
dataclass! {
    Context { text, hits, confidence }
    CollectionInfo { name, sources }
    Stored { source, created, references, added, changed, unchanged, removed,
        observations_removed, metadata_changed, redacted }
    Deleted { passages, turns, vectors, hints, observations, entities, purged }
    SourceInfo { id, kind, title, collection, created, updated, metadata }
    DetectedLanguage { language, passages }
    Stats {
        documents, conversations, turns, passages, entities, observations, edges, vectors, hints, vector_model,
        vector_dimension, vector_min_similarity, languages, detected, typeahead, passage_sizes, schema_version, file_bytes
    }
    Scores { fused, evidence, similarity, confidence, reranked }
    Hit {
        reference, merged, kind, source, title, heading, collection, store, time, role, author, key,
        source_metadata, turn_metadata, text, truncated, channels, phrasing, scores
    }
    EntityInfo { id, kind, name, aliases, attrs, merged }
    Observed { added, unchanged, entities_created, redacted }
    Edge { subject, subject_name, relation, object, object_name, count, weight, valid_from, last_seen, valid_to }
    HistoryEntry { edge, observations }
    Mention { entity, name, text, start, end }
    Passage { reference, heading, text }
    PassageItem { source, passage, before, after }
    TurnItem { source, turn, before, after }
    EntityItem { entity, edges }
    Observation { subject, relation, object, at, weight, source }
    RelationSpec { name, kind, half_life_days }
    Document { id, text, title, collection, time, metadata }
    PassageSizes { tail, target_min, target_max, max }
    PendingHint { reference, title, heading, role, author, text }
    WorkerStatus { embedded, is_idle, last_error }
}

impl<T: ToPython> ToPython for Option<T> {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        match self {
            Some(value) => value.to_python(py),
            None => Ok(py.None().into_bound(py)),
        }
    }
}

impl<T: ToPython> ToPython for Vec<T> {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        let items = self
            .iter()
            .map(|item| item.to_python(py))
            .collect::<PyResult<Vec<_>>>()?;
        Ok(PyList::new(py, items)?.into_any())
    }
}

impl ToPython for Timestamp {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        time::to_python(py, *self)
    }
}

impl ToPython for Reference {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        self.to_string().into_bound_py_any(py)
    }
}

impl ToPython for Value {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        match self {
            // Most items have no metadata.
            Self::Null => ().to_python(py),
            _ => py
                .import("json")?
                .call_method1("loads", (self.to_string(),)),
        }
    }
}

impl ToPython for Object {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        match self {
            Self::Entity(id) => new(py, "EntityObject", &[("id", id)]),
            Self::Value(value) => new(py, "ValueObject", &[("value", value)]),
            _ => Err(unknown_variant()),
        }
    }
}

impl ToPython for Origin {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        match self {
            Self::Item(reference) => new(py, "ItemOrigin", &[("reference", reference)]),
            Self::Source(id) => new(py, "SourceOrigin", &[("id", id)]),
            _ => Err(unknown_variant()),
        }
    }
}

impl ToPython for StoredTurn {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        new(
            py,
            "StoredTurn",
            &[
                ("reference", &self.reference),
                ("role", &self.turn.role),
                ("author", &self.turn.author),
                ("time", &self.turn.time),
                ("text", &self.turn.text),
                ("metadata", &self.turn.metadata),
                ("key", &self.turn.key),
            ],
        )
    }
}

impl ToPython for PendingVector {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        new(
            py,
            "PendingVector",
            &[
                ("reference", &self.reference),
                ("part", &self.part),
                ("title", &self.title),
                ("heading", &self.heading),
                ("role", &self.role),
                ("author", &self.author),
                ("text", &self.text),
                ("hints", &self.hints),
                ("text_to_embed", &self.text_to_embed()),
            ],
        )
    }
}

impl ToPython for Item {
    fn to_python<'py>(&self, py: Python<'py>) -> Converted<'py> {
        match self {
            Self::Document(item) => item.to_python(py),
            Self::Turn(item) => item.to_python(py),
            Self::Entity(item) => item.to_python(py),
            _ => Err(unknown_variant()),
        }
    }
}
