//! The plain data the API takes and returns, apart from the graph, vector and search types.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Language, Reference, Result, Timestamp};

/// Longest id or label in bytes. They are keys in several indexes.
const MAX_KEY_BYTES: usize = 1024;

/// The two kinds of sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// A text split into passages.
    Document,
    /// A sequence of turns.
    Conversation,
}

impl SourceKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Conversation => "conversation",
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        match text {
            "document" => Ok(Self::Document),
            "conversation" => Ok(Self::Conversation),
            other => Err(Error::corrupt(format!("unknown source kind {other:?}"))),
        }
    }

    /// The reference to item `n` of a source of this kind.
    pub(crate) fn item(self, source: &str, n: u32) -> Reference {
        let source = source.to_owned();
        match self {
            Self::Document => Reference::Document { source, n },
            Self::Conversation => Reference::Turn { source, n },
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A note, a wiki page, any Markdown or plain text.
///
/// ```
/// use memoryd::Document;
///
/// let document = Document {
///     title: Some("Retry policy".into()),
///     ..Document::new("notes/retries.md", "Payments are retried three times.")
/// };
/// # assert_eq!(document.id, "notes/retries.md");
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// Chosen by the caller and unique among documents and conversations. Storing the same id again replaces the
    /// document.
    pub id: String,
    /// Shown with every hit and searched with a high weight.
    pub title: Option<String>,
    /// Kept byte for byte, apart from redaction.
    pub text: String,
    /// A label to filter by, for example a project.
    pub collection: Option<String>,
    /// When the content was last changed. Without it, the time of the call; storing an identical document again then
    /// leaves its time alone.
    pub time: Option<Timestamp>,
    /// Anything the caller wants to keep with the source. Not searched.
    #[serde(default)]
    pub meta: Value,
}

impl Document {
    /// A document with nothing but an id and a text.
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            text: text.into(),
            collection: None,
            time: None,
            meta: Value::Null,
        }
    }
}

/// The conversation turns are added to. A plain id converts into it.
///
/// Fields that are `None` leave what is stored unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conversation {
    /// Chosen by the caller and unique among documents and conversations.
    pub id: String,
    /// Shown with every hit and searched with a high weight.
    pub title: Option<String>,
    /// A label to filter by, for example a project.
    pub collection: Option<String>,
    /// Anything the caller wants to keep with the source. Not searched.
    pub meta: Option<Value>,
}

impl<T: Into<String>> From<T> for Conversation {
    fn from(id: T) -> Self {
        Self {
            id: id.into(),
            title: None,
            collection: None,
            meta: None,
        }
    }
}

/// One message of a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// `user`, `assistant`, `tool`, `system` or any other name.
    pub role: String,
    /// Who wrote it, where the role does not say.
    pub author: Option<String>,
    /// When it was written. Without it, the time of the call.
    pub time: Option<Timestamp>,
    /// Kept byte for byte, apart from redaction.
    pub text: String,
}

impl Turn {
    /// A turn with nothing but a role and a text.
    pub fn new(role: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            author: None,
            time: None,
            text: text.into(),
        }
    }
}

/// What a call to [`put_document`](crate::Store::put_document) or [`put_turns`](crate::Store::put_turns) did.
///
/// Items are passages of a document or turns of a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The source id.
    pub source: String,
    /// True when the source did not exist before.
    pub created: bool,
    /// The items of this call in order: every passage of the document, or every turn passed in.
    pub references: Vec<Reference>,
    /// Items written.
    pub added: usize,
    /// Items that were already stored exactly like this.
    pub unchanged: usize,
    /// Passages of the previous version of a document that are gone.
    pub removed: usize,
    /// Observations that were derived from removed passages and are gone with them.
    pub observations_removed: usize,
    /// Texts the redaction changed.
    pub redacted: usize,
}

/// What a deletion removed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deleted {
    /// Passages of documents.
    pub passages: usize,
    /// Turns of conversations.
    pub turns: usize,
    /// Vectors.
    pub vectors: usize,
    /// Observations.
    pub observations: usize,
    /// Entities, including those that only existed because of a removed observation.
    pub entities: usize,
    /// True when the write-ahead log was emptied, so the deleted text is in none of the store's files. False when a
    /// reader on another connection prevented it; the next deletion or the last close does it then.
    pub purged: bool,
}

/// A source without its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceInfo {
    /// The source id.
    pub id: String,
    /// Document or conversation.
    pub kind: SourceKind,
    /// The title, if one was given.
    pub title: Option<String>,
    /// The collection, if one was given.
    pub collection: Option<String>,
    /// Time of the first version or the earliest turn.
    pub created: Timestamp,
    /// Time of the current version or the latest turn.
    pub updated: Timestamp,
    /// What the caller stored with it.
    #[serde(default)]
    pub meta: Value,
}

/// The kinds of items a search can return.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    /// A passage of a document.
    Document,
    /// A turn of a conversation.
    Turn,
    /// An entity of the knowledge graph.
    Entity,
}

/// Restricts a search or a listing. The default lets everything through.
///
/// With anything but `kinds` set, an entity is returned only for facts whose observations pass the filter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    /// Only these kinds; empty for all.
    pub kinds: Vec<ItemKind>,
    /// Only sources in one of these collections; empty for all.
    pub collections: Vec<String>,
    /// Only items from this time on.
    pub after: Option<Timestamp>,
    /// Only items from before this time.
    pub before: Option<Timestamp>,
    /// No items of these sources.
    pub exclude_sources: Vec<String>,
}

impl Filter {
    pub(crate) fn allows_kind(&self, kind: ItemKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    pub(crate) fn allows_time(&self, time: Timestamp) -> bool {
        self.after.is_none_or(|after| time >= after)
            && self.before.is_none_or(|before| time < before)
    }

    pub(crate) fn allows_source(&self, id: &str, collection: Option<&str>) -> bool {
        let in_collection = self.collections.is_empty()
            || collection.is_some_and(|label| self.collections.iter().any(|c| c == label));
        in_collection && !self.exclude_sources.iter().any(|excluded| excluded == id)
    }
}

/// Sizes of a store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    /// Documents.
    pub documents: u64,
    /// Conversations.
    pub conversations: u64,
    /// Turns of all conversations.
    pub turns: u64,
    /// Searchable passages of documents and turns.
    pub passages: u64,
    /// Entities, merged ones included.
    pub entities: u64,
    /// Observations.
    pub observations: u64,
    /// Edges derived from the observations.
    pub edges: u64,
    /// Passages with a vector.
    pub vectors: u64,
    /// The model the vectors come from.
    pub vector_model: Option<String>,
    /// The dimension of the vectors.
    pub vector_dimension: Option<usize>,
    /// Languages of the text index.
    pub languages: Vec<Language>,
    /// Schema version of the file.
    pub schema_version: u32,
    /// Size of the database file and its write-ahead log.
    pub file_bytes: u64,
}

/// Checks an id, a label or a name: something visible, on one line, of bounded length.
pub(crate) fn check_key(field: &'static str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::invalid(field, "must not be empty"));
    }
    if value.len() > MAX_KEY_BYTES {
        return Err(Error::invalid(
            field,
            format!("must not be longer than {MAX_KEY_BYTES} bytes"),
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(Error::invalid(
            field,
            "must not contain line breaks or control characters",
        ));
    }
    Ok(())
}
