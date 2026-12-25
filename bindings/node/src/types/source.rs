use memoryd::{Error, Result};
use napi_derive::napi;
use serde_json::Value;

use super::all;
use super::options::PassageSizes;
use super::{name, names, strings};
use crate::value::{Date, Json};

/// A note, a wiki page, any Markdown or plain text.
#[napi(object)]
pub struct Document {
    /// Chosen by the caller and unique among documents and conversations. Storing the same id again replaces the
    /// document.
    pub id: String,
    /// Shown with every hit and searched with a high weight.
    pub title: Option<String>,
    /// Kept as given, apart from redaction. At most 16 MiB of UTF-8.
    pub text: String,
    /// A label to filter by, for example a project.
    pub collection: Option<String>,
    /// When the content was last changed. Without it, the time of the call; storing an identical document again then
    /// leaves its time alone.
    #[napi(ts_type = "Date")]
    pub time: Option<Date>,
    /// Any JSON data to keep with the source. Not searched.
    #[napi(ts_type = "unknown")]
    pub metadata: Option<Json>,
}

impl TryFrom<Document> for memoryd::Document {
    type Error = Error;

    fn try_from(document: Document) -> Result<Self> {
        Ok(Self {
            title: document.title,
            collection: document.collection,
            time: document.time.map(TryInto::try_into).transpose()?,
            metadata: document.metadata.map_or(Value::Null, |metadata| metadata.0),
            ..Self::new(document.id, document.text)
        })
    }
}

impl From<memoryd::Document> for Document {
    fn from(document: memoryd::Document) -> Self {
        Self {
            id: document.id,
            title: document.title,
            text: document.text,
            collection: document.collection,
            time: document.time.map(Into::into),
            metadata: Some(Json(document.metadata)),
        }
    }
}

/// The conversation turns are added to. Fields that are left out do not change what is stored.
#[napi(object, object_to_js = false)]
pub struct Conversation {
    /// Chosen by the caller and unique among documents and conversations.
    pub id: String,
    /// Shown with every hit and searched with a high weight.
    pub title: Option<String>,
    /// A label to filter by, for example a project.
    pub collection: Option<String>,
    /// Any JSON data to keep with the source. Not searched.
    #[napi(ts_type = "unknown")]
    pub metadata: Option<Json>,
}

impl From<Conversation> for memoryd::Conversation {
    fn from(conversation: Conversation) -> Self {
        Self {
            title: conversation.title,
            collection: conversation.collection,
            metadata: conversation.metadata.map(|metadata| metadata.0),
            ..Self::new(conversation.id)
        }
    }
}

/// One message of a conversation.
#[napi(object, object_to_js = false)]
pub struct Turn {
    /// `user`, `assistant`, `tool`, `system` or any other name.
    pub role: String,
    /// Who wrote it, where the role does not say.
    pub author: Option<String>,
    /// When it was written. Without it, the time of the call.
    #[napi(ts_type = "Date")]
    pub time: Option<Date>,
    /// Kept as given, apart from redaction. At most 16 MiB of UTF-8.
    pub text: String,
    /// Any JSON data to keep with the turn, for example the id of a tool call. Not searched.
    #[napi(ts_type = "unknown")]
    pub metadata: Option<Json>,
    /// An id the caller has for the turn, unique within the conversation. A turn that is stored again under its key is
    /// recognised by it, also when its text has changed. Not searched, and not redacted.
    pub key: Option<String>,
}

impl TryFrom<Turn> for memoryd::Turn {
    type Error = Error;

    fn try_from(turn: Turn) -> Result<Self> {
        Ok(Self {
            author: turn.author,
            time: turn.time.map(TryInto::try_into).transpose()?,
            metadata: turn.metadata.map_or(Value::Null, |metadata| metadata.0),
            key: turn.key,
            ..Self::new(turn.role, turn.text)
        })
    }
}

/// What a call to `putDocument`, `putTurns` or `replaceTurns` did. Items are passages of a document or turns of a
/// conversation.
#[napi(object, object_from_js = false)]
pub struct Stored {
    /// The source id.
    pub source: String,
    /// True when the source did not exist before.
    pub created: bool,
    /// The items of this call in order: every passage of the document, or every turn passed in.
    pub references: Vec<String>,
    /// Items written.
    pub added: f64,
    /// Turns that were stored under the same key with another text, author, role or time. They keep their reference.
    pub changed: f64,
    /// Items that were already stored exactly like this. Says nothing about the source itself, see `metadataChanged`.
    pub unchanged: f64,
    /// Passages of the previous version of a document that are gone, or turns that `replaceTurns` removed.
    pub removed: f64,
    /// Observations that were derived from text that is gone, and are gone with it.
    pub observations_removed: f64,
    /// True when the source existed and its title, collection or metadata is another one now, or a document got another
    /// time from the caller.
    pub metadata_changed: bool,
    /// Texts the redaction changed.
    pub redacted: f64,
}

impl From<memoryd::Stored> for Stored {
    fn from(stored: memoryd::Stored) -> Self {
        Self {
            source: stored.source,
            created: stored.created,
            references: strings(stored.references),
            added: stored.added as f64,
            changed: stored.changed as f64,
            unchanged: stored.unchanged as f64,
            removed: stored.removed as f64,
            observations_removed: stored.observations_removed as f64,
            metadata_changed: stored.metadata_changed,
            redacted: stored.redacted as f64,
        }
    }
}

/// What a deletion removed.
#[napi(object, object_from_js = false)]
pub struct Deleted {
    /// Passages of documents and pieces of turns.
    pub passages: f64,
    /// Turns of conversations.
    pub turns: f64,
    /// Vectors.
    pub vectors: f64,
    /// Hints.
    pub hints: f64,
    /// Observations.
    pub observations: f64,
    /// Entities, including those that only existed because of a removed observation.
    pub entities: f64,
    /// True when the write-ahead log was emptied, so the deleted text is in none of the store's files. False when
    /// something prevented it, usually a reader. The deletion has happened all the same. Call `purge` later then, which
    /// also reports trouble with the file; the next deletion and the last close do it as well.
    pub purged: bool,
}

impl From<memoryd::Deleted> for Deleted {
    fn from(deleted: memoryd::Deleted) -> Self {
        Self {
            passages: deleted.passages as f64,
            turns: deleted.turns as f64,
            vectors: deleted.vectors as f64,
            hints: deleted.hints as f64,
            observations: deleted.observations as f64,
            entities: deleted.entities as f64,
            purged: deleted.purged,
        }
    }
}

/// A source without its text.
#[napi(object, object_from_js = false)]
pub struct SourceInfo {
    /// The source id.
    pub id: String,
    /// Document or conversation.
    #[napi(ts_type = "SourceKind")]
    pub kind: String,
    /// The title, if one was given.
    pub title: Option<String>,
    /// The collection, if one was given.
    pub collection: Option<String>,
    /// Time of the first version or the earliest turn.
    #[napi(ts_type = "Date")]
    pub created: Date,
    /// Time of the current version or the latest turn.
    #[napi(ts_type = "Date")]
    pub updated: Date,
    /// What the caller stored with it; `null` if nothing.
    #[napi(ts_type = "unknown")]
    pub metadata: Value,
}

impl From<memoryd::SourceInfo> for SourceInfo {
    fn from(source: memoryd::SourceInfo) -> Self {
        Self {
            id: source.id,
            kind: name(&source.kind),
            title: source.title,
            collection: source.collection,
            created: source.created.into(),
            updated: source.updated.into(),
            metadata: source.metadata,
        }
    }
}

/// A collection in use.
#[napi(object, object_from_js = false)]
pub struct CollectionInfo {
    /// The label.
    pub name: String,
    /// Documents and conversations with it.
    pub sources: f64,
}

impl From<memoryd::CollectionInfo> for CollectionInfo {
    fn from(collection: memoryd::CollectionInfo) -> Self {
        Self {
            name: collection.name,
            sources: collection.sources as f64,
        }
    }
}

/// Sizes of a store.
#[napi(object, object_from_js = false)]
pub struct Stats {
    /// Documents.
    pub documents: f64,
    /// Conversations.
    pub conversations: f64,
    /// Turns of all conversations.
    pub turns: f64,
    /// Searchable passages of documents and turns.
    pub passages: f64,
    /// Entities, merged ones included.
    pub entities: f64,
    /// Observations.
    pub observations: f64,
    /// Edges derived from the observations.
    pub edges: f64,
    /// Passages with a vector.
    pub vectors: f64,
    /// Passages, turns and sources with hints, those included for which there is nothing to say.
    pub hints: f64,
    /// The model the vectors come from.
    pub vector_model: Option<String>,
    /// The dimension of the vectors.
    pub vector_dimension: Option<f64>,
    /// The value of `setMinSimilarity`.
    pub vector_min_similarity: Option<f64>,
    /// The languages that passages are told apart into, see `Options.languages`.
    #[napi(ts_type = "Array<Language>")]
    pub languages: Vec<String>,
    /// The languages that passages were found to be in, the most frequent one first.
    pub detected: Vec<DetectedLanguage>,
    /// Whether there is an index for mode `'typeahead'`.
    pub typeahead: bool,
    /// Sizes text is split into.
    #[napi(ts_type = "Required<PassageSizes>")]
    pub passage_sizes: PassageSizes,
    /// Schema version of the file.
    pub schema_version: u32,
    /// Size of the database file and its write-ahead log.
    pub file_bytes: f64,
}

/// How many passages are in a language, see `Stats.detected`.
#[napi(object, object_from_js = false)]
pub struct DetectedLanguage {
    /// Missing for passages in a language without a stemmer, or in one that is not clear. A passage that tells nothing at
    /// all counts as English, or as the first one of the languages that were chosen.
    #[napi(ts_type = "Language")]
    pub language: Option<String>,
    /// Passages with at least a sentence in it. One in two languages counts for both.
    pub passages: f64,
}

impl From<memoryd::DetectedLanguage> for DetectedLanguage {
    fn from(detected: memoryd::DetectedLanguage) -> Self {
        Self {
            language: detected.language.map(|language| name(&language)),
            passages: detected.passages as f64,
        }
    }
}

impl From<memoryd::Stats> for Stats {
    fn from(stats: memoryd::Stats) -> Self {
        Self {
            documents: stats.documents as f64,
            conversations: stats.conversations as f64,
            turns: stats.turns as f64,
            passages: stats.passages as f64,
            entities: stats.entities as f64,
            observations: stats.observations as f64,
            edges: stats.edges as f64,
            vectors: stats.vectors as f64,
            hints: stats.hints as f64,
            vector_model: stats.vector_model,
            vector_dimension: stats.vector_dimension.map(|dimension| dimension as f64),
            vector_min_similarity: stats.vector_min_similarity,
            languages: names(&stats.languages),
            detected: all(stats.detected),
            typeahead: stats.typeahead,
            passage_sizes: stats.passage_sizes.into(),
            schema_version: stats.schema_version,
            file_bytes: stats.file_bytes as f64,
        }
    }
}
