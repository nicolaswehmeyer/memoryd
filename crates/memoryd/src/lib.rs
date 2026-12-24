//! Long-term memory for AI agents in one SQLite file.
//!
//! A [`Store`] keeps documents, conversations and a temporal knowledge graph and searches them together. Text is stored
//! verbatim and nothing calls a model. A search returns at most as much text as asked for, and nothing at all when
//! nothing is good enough.
//!
//! ```
//! use memoryd::{Document, Object, Observation, Options, Query, Store};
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
//! store.observe(&[Observation {
//!     source: Some(memoryd::Origin::Item(stored.references[0].clone())),
//!     ..Observation::new("Mira", "reviews", Object::value("the payment retry limit"))
//! }])?;
//!
//! for hit in store.search(&Query::new("What does Mira want to review?").budget(1200))? {
//!     println!("{} {}", hit.reference, hit.text);
//! }
//!
//! // Deleting a source also deletes the facts found in it.
//! store.delete_source("decisions/0007")?;
//! assert!(store.search(&Query::new("payments Mira"))?.is_empty());
//! # Ok::<(), memoryd::Error>(())
//! ```
//!
//! Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to
//! label it as such.

#![deny(missing_docs)]
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod db;
mod error;
mod graph;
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

pub use error::{Error, Result};
pub use graph::{
    Edge, Entity, EntityInfo, HistoryEntry, Mention, NeighborQuery, Object, Observation, Observed,
    Origin, RelationKind, RelationSpec,
};
pub use item::{EntityItem, Item, Passage, PassageItem, StoredTurn, TurnItem};
pub use model::{
    Conversation, Deleted, Document, Filter, ItemKind, SourceInfo, SourceKind, Stats, Stored, Turn,
};
pub use options::{ColumnWeights, Options, PassageSizes, Tuning};
pub use redact::{Redaction, Redactor};
pub use reference::Reference;
pub use search::{Channel, ChannelWeights, Channels, Fusion, Hit, Mode, Query, Scores};
pub use store::Store;
pub use text::Language;
pub use time::Timestamp;
pub use vectors::{PassageVector, PendingVector};
