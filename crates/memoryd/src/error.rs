use std::path::PathBuf;

use crate::{Reference, SourceKind};

/// Result of every fallible call in this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong.
///
/// Variants are stable: new ones may be added, existing ones keep their meaning.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The source, passage, turn or entity does not exist, or no longer exists.
    #[error("not found: {0}")]
    NotFound(String),

    /// An argument was rejected before anything was written.
    #[error("invalid {field}: {reason}")]
    InvalidInput {
        /// The argument or field at fault.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },

    /// A string is not of the form `doc:<source>#<n>`, `turn:<source>#<n>` or `entity:<id>`.
    #[error("invalid reference: {0:?}")]
    InvalidReference(String),

    /// The source id is already taken by a source of the other kind.
    #[error("source {id:?} is a {actual}, not a {expected}")]
    SourceKindMismatch {
        /// The source id.
        id: String,
        /// The kind the call needed.
        expected: SourceKind,
        /// The kind the store has under that id.
        actual: SourceKind,
    },

    /// A vector comes from another model than the vectors already stored.
    #[error("the store holds vectors of model {stored:?}, got {given:?}")]
    ModelMismatch {
        /// The model recorded in the store.
        stored: String,
        /// The model passed by the caller.
        given: String,
    },

    /// A vector has the wrong number of dimensions.
    #[error("expected a vector with {expected} dimensions, got {given}")]
    DimensionMismatch {
        /// The dimension recorded in the store.
        expected: usize,
        /// The dimension passed by the caller.
        given: usize,
    },

    /// The file is a database, but not one written by memoryd, or it is not a database at all.
    #[error("{} is not a memoryd store", .0.display())]
    NotAStore(PathBuf),

    /// The file was written by a newer version of memoryd.
    #[error(
        "the store has schema version {found}, this build supports up to {supported}; upgrade memoryd"
    )]
    NewerSchema {
        /// The version recorded in the file.
        found: u32,
        /// The newest version this build can read.
        supported: u32,
    },

    /// An import needs an empty store.
    #[error("the store at {} is not empty", .0.display())]
    NotEmpty(PathBuf),

    /// A line of an import is malformed or contradicts an earlier one. Nothing was imported.
    #[error("import failed at line {line}: {reason}")]
    Import {
        /// Line number, starting at 1.
        line: usize,
        /// What is wrong with it.
        reason: String,
    },

    /// Another connection held the database lock for longer than the busy timeout.
    #[error("the store is locked by another writer")]
    Busy,

    /// Reading an import or writing an export failed.
    #[error("i/o error")]
    Io(#[from] std::io::Error),

    /// SQLite reported an error: a full disk, missing permissions, a damaged file.
    #[error("storage error: {0}")]
    Storage(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    pub(crate) fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidInput {
            field,
            reason: reason.into(),
        }
    }

    pub(crate) fn missing(reference: &Reference) -> Self {
        Self::NotFound(reference.to_string())
    }

    /// A value read from the store does not parse, so the file was changed by something else.
    pub(crate) fn corrupt(what: impl Into<String>) -> Self {
        Self::Storage(what.into().into())
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
                Self::Busy
            }
            _ => Self::Storage(Box::new(error)),
        }
    }
}
