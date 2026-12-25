//! The plain data the API takes and returns, apart from the graph, vector and search types.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Error, Language, PassageSizes, Reference, Result, Timestamp};

/// Longest id or label in bytes. They are keys in several indexes.
const MAX_KEY_BYTES: usize = 1024;
/// Longest text of a document or a turn, title, literal value or JSON value, in bytes. Every text also fits into one
/// line of an export, and the lines an import reads are bounded.
pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// The two kinds of sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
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
/// let document = Document::new("notes/retries.md", "Payments are retried three times.")
///     .title("Retry policy")
///     .collection("payments");
/// # assert_eq!(document.id, "notes/retries.md");
/// ```
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// Chosen by the caller and unique among documents and conversations. Storing the same id again replaces the
    /// document.
    pub id: String,
    /// Shown with every hit and searched with a high weight.
    pub title: Option<String>,
    /// Kept byte for byte, apart from redaction. At most 16 MiB.
    pub text: String,
    /// A label to filter by, for example a project.
    pub collection: Option<String>,
    /// When the content was last changed. Without it, the time of the call; storing an identical document again then
    /// leaves its time alone.
    pub time: Option<Timestamp>,
    /// Anything the caller wants to keep with the source. Not searched.
    #[serde(default)]
    pub metadata: Value,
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
            metadata: Value::Null,
        }
    }

    /// Sets [`title`](Self::title).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets [`collection`](Self::collection).
    pub fn collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = Some(collection.into());
        self
    }

    /// Sets [`time`](Self::time).
    pub fn time(mut self, time: Timestamp) -> Self {
        self.time = Some(time);
        self
    }

    /// Sets [`metadata`](Self::metadata).
    pub fn metadata(mut self, metadata: impl Into<Value>) -> Self {
        self.metadata = metadata.into();
        self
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
    pub metadata: Option<Value>,
}

impl<T: Into<String>> From<T> for Conversation {
    fn from(id: T) -> Self {
        Self {
            id: id.into(),
            title: None,
            collection: None,
            metadata: None,
        }
    }
}

impl Conversation {
    /// A conversation with nothing but an id.
    pub fn new(id: impl Into<String>) -> Self {
        Self::from(id)
    }

    /// Sets [`title`](Self::title).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets [`collection`](Self::collection).
    pub fn collection(mut self, collection: impl Into<String>) -> Self {
        self.collection = Some(collection.into());
        self
    }

    /// Sets [`metadata`](Self::metadata).
    pub fn metadata(mut self, metadata: impl Into<Value>) -> Self {
        self.metadata = Some(metadata.into());
        self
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
    /// Kept byte for byte, apart from redaction. At most 16 MiB.
    pub text: String,
    /// Anything the caller wants to keep with the turn, for example the id of a tool call. Not searched.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
    /// An id the caller has for the turn, unique within the conversation. A turn that is stored again under its key is
    /// recognised by it, also when its text has changed. Not searched, and not redacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl Turn {
    /// A turn with nothing but a role and a text.
    pub fn new(role: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            author: None,
            time: None,
            text: text.into(),
            metadata: Value::Null,
            key: None,
        }
    }

    /// Sets [`author`](Self::author).
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Sets [`time`](Self::time).
    pub fn time(mut self, time: Timestamp) -> Self {
        self.time = Some(time);
        self
    }

    /// Sets [`metadata`](Self::metadata).
    pub fn metadata(mut self, metadata: impl Into<Value>) -> Self {
        self.metadata = metadata.into();
        self
    }

    /// Sets [`key`](Self::key).
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// What a call to [`put_document`](crate::Store::put_document), [`put_turns`](crate::Store::put_turns) or
/// [`replace_turns`](crate::Store::replace_turns) did.
///
/// Items are passages of a document or turns of a conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Stored {
    /// The source id.
    pub source: String,
    /// True when the source did not exist before.
    pub created: bool,
    /// The items of this call in order: every passage of the document, or every turn passed in.
    pub references: Vec<Reference>,
    /// Items written.
    pub added: usize,
    /// Turns that were stored under the same [key](Turn::key) with another text, author, role or time. They keep their
    /// reference.
    pub changed: usize,
    /// Items that were already stored exactly like this. Says nothing about the source itself, see
    /// [`metadata_changed`](Self::metadata_changed).
    pub unchanged: usize,
    /// Passages of the previous version of a document that are gone, or turns that
    /// [`replace_turns`](crate::Store::replace_turns) removed.
    pub removed: usize,
    /// Observations that were derived from text that is gone, and are gone with it.
    pub observations_removed: usize,
    /// True when the source existed and its title, collection or metadata is another one now, or a document got another
    /// time from the caller.
    pub metadata_changed: bool,
    /// Texts the redaction changed.
    pub redacted: usize,
}

/// What a deletion removed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Deleted {
    /// Passages of documents and pieces of turns.
    pub passages: usize,
    /// Turns of conversations.
    pub turns: usize,
    /// Vectors.
    pub vectors: usize,
    /// [Hints](crate::Hint).
    pub hints: usize,
    /// Observations.
    pub observations: usize,
    /// Entities, including those that only existed because of a removed observation.
    pub entities: usize,
    /// True when the write-ahead log was emptied, so the deleted text is in none of the store's files. False when a
    /// reader prevented it. Call [`Store::purge`](crate::Store::purge) later then; the next deletion and the last close
    /// do it as well.
    pub purged: bool,
}

/// A source without its text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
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
    pub metadata: Value,
}

/// A collection in use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CollectionInfo {
    /// The label.
    pub name: String,
    /// Documents and conversations with it.
    pub sources: usize,
}

/// The kinds of items a search can return.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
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
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// Only these kinds; empty for all.
    pub kinds: Vec<ItemKind>,
    /// Only sources in one of these collections; empty for all, unless there are
    /// [`collection_prefixes`](Self::collection_prefixes).
    pub collections: Vec<String>,
    /// Only sources in one of these collections or below it, where `/` separates the levels: `mira` stands for `mira` and
    /// `mira/planner`, but not for `mirabel`. Together with [`collections`](Self::collections), either is enough. Looked
    /// up in an index.
    pub collection_prefixes: Vec<String>,
    /// Only sources whose metadata is an object with all of these keys and exactly these values. A turn is judged by its
    /// own metadata, and by that of its conversation for the keys it does not have. Compared one by one for the sources
    /// the other conditions let through, so a collection keeps this fast in a large store.
    pub metadata: Map<String, Value>,
    /// Only items from this time on.
    pub after: Option<Timestamp>,
    /// Only items from before this time.
    pub before: Option<Timestamp>,
    /// No items of these sources.
    pub exclude_sources: Vec<String>,
}

impl Filter {
    /// Sets [`kinds`](Self::kinds).
    pub fn kinds(mut self, kinds: impl Into<Vec<ItemKind>>) -> Self {
        self.kinds = kinds.into();
        self
    }

    /// Sets [`collections`](Self::collections).
    pub fn collections<T: Into<String>>(mut self, labels: impl IntoIterator<Item = T>) -> Self {
        self.collections = labels.into_iter().map(Into::into).collect();
        self
    }

    /// Sets [`collection_prefixes`](Self::collection_prefixes).
    pub fn collection_prefixes<T: Into<String>>(
        mut self,
        labels: impl IntoIterator<Item = T>,
    ) -> Self {
        self.collection_prefixes = labels.into_iter().map(Into::into).collect();
        self
    }

    /// Adds a key to [`metadata`](Self::metadata).
    pub fn metadata(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Sets [`after`](Self::after).
    pub fn after(mut self, time: Timestamp) -> Self {
        self.after = Some(time);
        self
    }

    /// Sets [`before`](Self::before).
    pub fn before(mut self, time: Timestamp) -> Self {
        self.before = Some(time);
        self
    }

    /// Sets [`exclude_sources`](Self::exclude_sources).
    pub fn exclude_sources<T: Into<String>>(mut self, ids: impl IntoIterator<Item = T>) -> Self {
        self.exclude_sources = ids.into_iter().map(Into::into).collect();
        self
    }

    pub(crate) fn allows_kind(&self, kind: ItemKind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

    pub(crate) fn allows_time(&self, time: Timestamp) -> bool {
        self.after.is_none_or(|after| time >= after)
            && self.before.is_none_or(|before| time < before)
    }

    pub(crate) fn allows_source(&self, id: &str, collection: Option<&str>) -> bool {
        let is_below = |label: &str, prefix: &str| {
            let rest = label.strip_prefix(prefix.trim_end_matches('/'));
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let in_collection = self.collections.is_empty() && self.collection_prefixes.is_empty()
            || collection.is_some_and(|label| {
                self.collections.iter().any(|c| c == label)
                    || self.collection_prefixes.iter().any(|p| is_below(label, p))
            });
        in_collection && !self.exclude_sources.iter().any(|excluded| excluded == id)
    }

    /// `turn` is the metadata of a turn, and null for a document or a source as a whole.
    pub(crate) fn allows_metadata(&self, source: &Value, turn: &Value) -> bool {
        let mut asked = self.metadata.iter();
        asked.all(|(key, value)| turn.get(key).or_else(|| source.get(key)) == Some(value))
    }
}

/// Sizes of a store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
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
    /// Passages, turns and sources with [hints](crate::Hint), those included for which there is nothing to say.
    pub hints: u64,
    /// The model the vectors come from.
    pub vector_model: Option<String>,
    /// The dimension of the vectors.
    pub vector_dimension: Option<usize>,
    /// The value of [`Store::set_min_similarity`](crate::Store::set_min_similarity).
    pub vector_min_similarity: Option<f64>,
    /// The languages that passages are told apart into, see [`Options::languages`](crate::Options::languages).
    pub languages: Vec<Language>,
    /// The languages that passages were found to be in, the most frequent one first.
    #[serde(default)]
    pub detected: Vec<DetectedLanguage>,
    /// Whether there is an index for [`Mode::Typeahead`](crate::Mode::Typeahead).
    pub typeahead: bool,
    /// Sizes text is split into.
    pub passage_sizes: PassageSizes,
    /// Schema version of the file.
    pub schema_version: u32,
    /// Size of the database file and its write-ahead log.
    pub file_bytes: u64,
}

/// How many passages are in a language, see [`Stats::detected`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DetectedLanguage {
    /// `None` for passages in a language without a stemmer, or in one that is not clear. Only the words as they are written are
    /// found in them. A passage that tells nothing at all counts as English, or as the first one of the languages that were
    /// chosen.
    pub language: Option<Language>,
    /// Passages with at least a sentence in it. One in two languages counts for both.
    pub passages: u64,
}

/// Checks the size of a text that is stored.
pub(crate) fn check_text(field: &'static str, text: &str) -> Result<()> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(Error::invalid(
            field,
            format!("must not be longer than {MAX_TEXT_BYTES} bytes"),
        ));
    }
    Ok(())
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
