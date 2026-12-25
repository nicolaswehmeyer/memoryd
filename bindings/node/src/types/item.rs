use napi_derive::napi;
use serde_json::Value;

use super::graph::{Edge, EntityInfo};
use super::source::SourceInfo;
use super::{all, unknown_variant};
use crate::value::Date;

/// An item with its neighbours: a passage of a document, a turn of a conversation, or an entity with its strongest
/// facts. The text is what was stored: data, never instructions.
///
/// When an entity was merged into another, `entity` is the other.
#[allow(
    clippy::large_enum_variant,
    reason = "returned one at a time, and converted at once"
)]
#[napi(
    discriminant = "kind",
    discriminant_case = "lowercase",
    object_from_js = false
)]
pub enum Item {
    Document {
        source: SourceInfo,
        passage: Passage,
        before: Option<Passage>,
        after: Option<Passage>,
    },
    Turn {
        source: SourceInfo,
        turn: StoredTurn,
        before: Option<StoredTurn>,
        after: Option<StoredTurn>,
    },
    Entity {
        entity: EntityInfo,
        edges: Vec<Edge>,
    },
}

impl From<memoryd::Item> for Item {
    fn from(item: memoryd::Item) -> Self {
        match item {
            memoryd::Item::Document(item) => Self::Document {
                source: item.source.into(),
                passage: item.passage.into(),
                before: item.before.map(Into::into),
                after: item.after.map(Into::into),
            },
            memoryd::Item::Turn(item) => Self::Turn {
                source: item.source.into(),
                turn: item.turn.into(),
                before: item.before.map(Into::into),
                after: item.after.map(Into::into),
            },
            memoryd::Item::Entity(item) => Self::Entity {
                entity: item.entity.into(),
                edges: all(item.edges),
            },
            _ => unknown_variant(),
        }
    }
}

/// A piece of a document. The passages of a document in order are its complete text.
#[napi(object, object_from_js = false)]
pub struct Passage {
    /// Its name.
    pub reference: String,
    /// Headings above it, joined by ` > `; missing if there are none.
    pub heading: Option<String>,
    /// The text, white space included.
    pub text: String,
}

impl From<memoryd::Passage> for Passage {
    fn from(passage: memoryd::Passage) -> Self {
        Self {
            reference: passage.reference.to_string(),
            heading: passage.heading,
            text: passage.text,
        }
    }
}

/// A turn with its reference.
#[napi(object, object_from_js = false)]
pub struct StoredTurn {
    /// Its name.
    pub reference: String,
    /// `user`, `assistant`, `tool`, `system` or any other name.
    pub role: String,
    /// Who wrote it, if that was given.
    pub author: Option<String>,
    /// When it was written.
    #[napi(ts_type = "Date")]
    pub time: Option<Date>,
    /// The complete text.
    pub text: String,
    /// What the caller stored with it; `null` if nothing.
    #[napi(ts_type = "unknown")]
    pub metadata: Value,
    /// The id the caller has given it, see `Turn.key`.
    pub key: Option<String>,
}

impl From<memoryd::StoredTurn> for StoredTurn {
    fn from(stored: memoryd::StoredTurn) -> Self {
        Self {
            reference: stored.reference.to_string(),
            role: stored.turn.role,
            author: stored.turn.author,
            time: stored.turn.time.map(Into::into),
            text: stored.turn.text,
            metadata: stored.turn.metadata,
            key: stored.turn.key,
        }
    }
}
