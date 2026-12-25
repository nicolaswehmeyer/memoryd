//! Small models for search by meaning that run on the CPU of the same machine.
//!
//! [`LocalEmbedder`] turns text into vectors and [`LocalReranker`] says how well a passage answers a question. Both load
//! their model on first use, use a bounded number of threads, and let go of it when nobody has asked for a while, see
//! [`Settings`]. With the feature `memoryd` they are an `Embedder` and a `Reranker` of the library.
//!
//! The files of a model belong into a [`ModelFolder`]. `ModelFolder::download` fetches them, from pinned revisions and
//! compared with a checksum; nothing else in this crate uses the network, and nothing downloads by itself. The checksum of a
//! known model is compared again whenever it is loaded.
//!
//! A program that wants the memory of a model back when it is let go uses the [`ReleasingAllocator`].
//!
//! ```no_run
//! use memoryd_models::{LocalEmbedder, Model, ModelFolder, Settings};
//!
//! let folder = ModelFolder::of_user()?;
//! # #[cfg(feature = "download")]
//! folder.download(Model::Multilingual)?;
//! let embedder = LocalEmbedder::new(&folder, Model::Multilingual, Settings::default())?;
//! let question = embedder.embed_query("Wann kommt der Zug?")?;
//! let passages = embedder.embed_passages(&["Der Zug kommt um acht.".to_owned()])?;
//! assert_eq!(question.len(), passages[0].len());
//! # Ok::<(), memoryd_models::Error>(())
//! ```

#![deny(missing_docs)]
#![warn(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod catalog;
mod embedder;
mod error;
mod folder;
mod memory;
mod reranker;
mod runner;
mod settings;
mod slot;

pub use catalog::{Model, Pooling, Recipe};
pub use embedder::LocalEmbedder;
pub use error::{Error, Result};
pub use folder::ModelFolder;
pub use memory::ReleasingAllocator;
pub use reranker::LocalReranker;
pub use settings::Settings;
