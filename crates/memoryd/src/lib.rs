//! Long-term memory for AI agents in one local file.
//!
//! A [`Store`] keeps documents, conversations and a temporal knowledge graph and searches them together. Text is stored
//! word for word, apart from keys and tokens, which [`Redaction::Default`] replaces, and nothing calls a model. A
//! search returns at most as much text as asked for, and nothing at all when no item contains enough of the query's
//! words. The default threshold is lenient: one matching word can be enough. [`Mode`] and [`Query::min_evidence`]
//! choose a stricter one. With [vectors](Store::embed_pending) a search also finds what shares no word with the query,
//! and then returns the nearest passages to every question unless it is strict.
//!
//! ```
//! use memoryd::{Document, Object, Observation, Options, Origin, Query, Store};
//!
//! # let directory = tempfile::tempdir().unwrap();
//! # let path = directory.path().join("memory.db");
//! let store = Store::open(&path, Options::default())?;
//! let stored = store.put_document(&Document::new(
//!     "decisions/0007",
//!     "We retry failed payments three times. Mira wants to look at the limit again in June.",
//! ))?;
//!
//! // Facts are stated by the caller and point back to where they were found.
//! let fact = Observation::new("Mira", "reviews", Object::value("the payment retry limit"));
//! store.observe(&[fact.source(Origin::Item(stored.references[0].clone()))])?;
//!
//! for hit in store.search(Query::new("What does Mira want to review?").budget(1200))? {
//!     println!("{} {}", hit.reference, hit.text);
//! }
//!
//! // Deleting a source also deletes the facts found in it.
//! store.delete_source("decisions/0007")?;
//! assert!(store.search(Query::new("payments Mira"))?.is_empty());
//! # Ok::<(), memoryd::Error>(())
//! ```
//!
//! Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to
//! label it as such.
//!
//! # One SQLite per process
//!
//! Within one process a store must only be opened through this library. When a second copy of SQLite, for example the
//! `sqlite3` module of Python or `node:sqlite`, opens and closes the same file, the operating system drops the locks this
//! library holds on it, and the store can be corrupted.
//! The same happens when code of the process reads or copies the file itself while the store is open; use
//! [`Store::backup`] for that. SQLite describes both under
//! [How To Corrupt An SQLite Database File](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application).
//! Other processes may read the file with any SQLite.
//!
//! # Compatibility
//!
//! This crate follows semantic versioning with these rules:
//!
//! - Types that calls return, and enums, are marked `#[non_exhaustive]` and can gain fields or variants in a minor
//!   release.
//! - Types that calls take ([`Document`], [`Conversation`], [`Turn`], [`Hint`], [`Entity`], [`Observation`], [`RelationSpec`],
//!   [`PassageVector`], [`Query`], [`Filter`], [`NeighborQuery`], [`Channels`], [`ChannelWeights`], [`Options`],
//!   [`WorkerOptions`]) can get
//!   new fields in a minor release too. Build them with their constructor and the methods named like the fields. A
//!   struct literal must end with `..` and such a value, for example `..Query::new("text")`.
//! - [`Tuning`], [`PassageSizes`] and [`ColumnWeights`] are experimental and can change in any release.
//! - In JSON, types that say what to do ([`Query`], [`Filter`], [`NeighborQuery`], [`Tuning`]) reject fields they do not
//!   know. Types that carry data ignore them.

#![deny(missing_docs)]
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

/// Compiles the example of the README.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

mod background;
mod calls;
mod context;
mod conversations;
mod db;
mod error;
mod federation;
mod graph;
mod hints;
mod hooks;
mod item;
mod model;
mod options;
mod passage;
mod redact;
mod reference;
mod search;
mod sources;
mod store;
mod text;
mod time;
mod transfer;
mod vectors;

pub use background::{EmbeddingWorker, WorkerOptions, WorkerStatus};
pub use context::{Context, Rendering};
pub use error::{Error, Missing, Result, StorageError, StorageErrorKind};
pub use federation::{Federation, Statistics};
pub use graph::{
    Edge, Entity, EntityInfo, HistoryEntry, Mention, NeighborQuery, Object, Observation, Observed,
    Origin, RelationKind, RelationSpec,
};
pub use hints::{Hint, PendingHint};
pub use hooks::{Embedder, ModelError, Reranker};
pub use item::{EntityItem, Item, Passage, PassageItem, StoredTurn, TurnItem};
pub use model::{
    CollectionInfo, Conversation, Deleted, DetectedLanguage, Document, Filter, ItemKind,
    SourceInfo, SourceKind, Stats, Stored, Turn,
};
pub use options::{ColumnWeights, Options, PassageSizes, Tuning};
pub use redact::{RedactError, Redacted, Redaction, Redactor};
pub use reference::Reference;
pub use search::{Channel, ChannelWeights, Channels, Fusion, Hit, Mode, Phrasing, Query, Scores};
pub use store::Store;
pub use text::Language;
pub use time::Timestamp;
pub use vectors::{PassageVector, PendingVector};
