use std::path::PathBuf;

use crate::Model;

/// Result of every fallible call in this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The files of the model are not on this machine, or not completely.
    #[error("the model {} is not in {}", .model.name(), .folder.display())]
    Missing {
        /// The model.
        model: Model,
        /// Where its files belong.
        folder: PathBuf,
    },
    /// There is no folder for models: none was named, and the user has no cache folder.
    #[error("no cache folder; name a folder for the models")]
    NoFolder,
    /// The model was asked for something it does not do, such as a reranker for a vector.
    #[error("the model {} makes no {wanted}", .model.name())]
    WrongKind {
        /// The model.
        model: Model,
        /// What it was asked for.
        wanted: &'static str,
    },
    /// A file could not be read, written or downloaded, or its checksum is wrong.
    #[error("{place}: {reason}")]
    File {
        /// The path or the address.
        place: String,
        /// What is wrong.
        reason: String,
    },
    /// The model could not be read or run.
    #[error("the model failed: {0}")]
    Runtime(#[source] Box<dyn std::error::Error + Send + Sync>),
}
