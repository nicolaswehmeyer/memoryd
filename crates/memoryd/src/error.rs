use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::ErrorCode;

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
    NotFound(Missing),

    /// An argument was rejected before anything was written.
    #[error("invalid {field}: {reason}")]
    InvalidInput {
        /// What is at fault, as a path: the kind of argument and the name its field has in JSON, joined by a dot.
        /// These paths are part of the API and the same in every language; a binding may change the case of the words.
        ///
        /// | Argument | Paths |
        /// |---|---|
        /// | [`Document`](crate::Document) | `document.id`, `document.title`, `document.text`, `document.collection`, `document.metadata` |
        /// | [`Conversation`](crate::Conversation) | `conversation.id`, `conversation.title`, `conversation.collection`, `conversation.metadata` |
        /// | [`Turn`](crate::Turn) | `turn.role`, `turn.author`, `turn.text`, `turn.metadata`, `turn.key` |
        /// | [`Hint`](crate::Hint) | `hint.target`, `hint.text` |
        /// | [`Entity`](crate::Entity) | `entity.id`, `entity.kind`, `entity.name`, `entity.aliases`, `entity.attrs` |
        /// | [`Observation`](crate::Observation) | `observation.subject`, `observation.relation`, `observation.object`, `observation.weight`, `observation.at` |
        /// | [`RelationSpec`](crate::RelationSpec) | `relation.name`, `relation.half_life_days` |
        /// | [`PassageVector`](crate::PassageVector) | `vector.vector`, `vector.model` |
        /// | [`Query`](crate::Query) | `query.vector`, `query.limit`, `query.fusion`, `query.min_evidence`, `query.min_similarity` |
        /// | [`Tuning`](crate::Tuning) | `tuning` or `tuning.<field>` |
        /// | the arguments of [`merge`](crate::Store::merge) and [`unmerge`](crate::Store::unmerge) | `merge.duplicate` |
        /// | any other single argument | `path`, `reference`, `timestamp`, `source`, `similarity` |
        field: Cow<'static, str>,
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

    /// The caller's [`Redactor`](crate::Redactor) failed. Nothing was stored.
    #[error("the redaction hook failed: {0}")]
    Redaction(#[source] Box<dyn std::error::Error + Send + Sync>),

    /// The caller's [`Embedder`](crate::Embedder) or [`Reranker`](crate::Reranker) failed.
    #[error("the model failed: {0}")]
    Model(#[source] Box<dyn std::error::Error + Send + Sync>),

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

    /// The file was written by an older version of memoryd, and the store was opened without
    /// [`Options::upgrade`](crate::Options::upgrade). It is unchanged.
    #[error(
        "the store has to be upgraded first (schema version {found}, this build writes {supported}), and was opened \
         without that"
    )]
    NeedsUpgrade {
        /// The version recorded in the file. The same as `supported` when only the text index has to be built again.
        found: u32,
        /// The version this build writes.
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

    /// The store was closed with [`Store::close`](crate::Store::close).
    #[error("the store is closed")]
    Closed,

    /// A hook that was called by the store tried to [close](crate::Store::close) it. The store stays open.
    #[error("the store cannot be closed from inside one of its own calls")]
    CloseInCall,

    /// Another connection held the database lock for longer than the busy timeout.
    #[error("the store is locked by another writer")]
    Busy,

    /// Reading an import, writing an export or creating a file failed.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// The database file could not be read or written.
    #[error(transparent)]
    Storage(StorageError),
}

/// What a call did not find.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Missing {
    /// No document or conversation has this id.
    Source(String),
    /// No passage or turn has this reference.
    Item(Reference),
    /// The passage or turn exists, but has fewer pieces.
    Part {
        /// The passage or turn.
        reference: Reference,
        /// The piece asked for.
        part: u32,
    },
    /// No turn of the conversation has this [key](crate::Turn::key).
    Key {
        /// The conversation.
        conversation: String,
        /// The key asked for.
        key: String,
    },
    /// No entity has this id.
    Entity(String),
    /// No observation of this subject and relation is stored exactly like the one given.
    Observation {
        /// The subject.
        subject: String,
        /// The relation.
        relation: String,
    },
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(id) => write!(f, "source {id:?}"),
            Self::Item(reference) => write!(f, "{reference}"),
            Self::Part { reference, part } => write!(f, "{reference} part {part}"),
            Self::Key { conversation, key } => {
                write!(f, "a turn with the key {key:?} in {conversation:?}")
            }
            Self::Entity(id) => write!(f, "entity {id:?}"),
            Self::Observation { subject, relation } => {
                write!(
                    f,
                    "an observation of {subject:?} and {relation:?} like this one"
                )
            }
        }
    }
}

/// Why the database file could not be used.
#[derive(Clone, Debug)]
pub struct StorageError {
    kind: StorageErrorKind,
    /// The words of SQLite, or of this crate when it found the damage.
    detail: String,
    path: Option<PathBuf>,
    code: Option<ErrorCode>,
}

/// The kinds of [`StorageError`] a caller can react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StorageErrorKind {
    /// The disk is full.
    Full,
    /// The file or its folder cannot be written to.
    ReadOnly,
    /// The file could not be opened: a missing folder or missing permissions.
    CannotOpen,
    /// The file is damaged or was changed by something else.
    Corrupt,
    /// The operating system reported a failure while reading or writing.
    Io,
    /// Anything else.
    Other,
}

impl StorageError {
    /// What to react to.
    pub fn kind(&self) -> StorageErrorKind {
        self.kind
    }

    /// The store, where it is known.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn code(&self) -> Option<ErrorCode> {
        self.code
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(path) => write!(f, "the store {}", path.display())?,
            None => f.write_str("the store")?,
        }
        f.write_str(match self.kind {
            StorageErrorKind::Full => " cannot be written because the disk is full",
            StorageErrorKind::ReadOnly => " cannot be written because it is read-only",
            StorageErrorKind::CannotOpen => {
                " cannot be opened; check that its folder exists and is accessible"
            }
            StorageErrorKind::Corrupt => " is damaged",
            StorageErrorKind::Io => " cannot be read or written",
            StorageErrorKind::Other => " reported an error",
        })?;
        write!(f, " ({})", self.detail)
    }
}

impl std::error::Error for StorageError {}

impl Error {
    pub(crate) fn invalid(field: impl Into<Cow<'static, str>>, reason: impl Into<String>) -> Self {
        Self::InvalidInput {
            field: field.into(),
            reason: reason.into(),
        }
    }

    pub(crate) fn missing(reference: &Reference) -> Self {
        Self::NotFound(match reference {
            Reference::Entity { id } => Missing::Entity(id.clone()),
            item => Missing::Item(item.clone()),
        })
    }

    pub(crate) fn missing_source(id: &str) -> Self {
        Self::NotFound(Missing::Source(id.to_owned()))
    }

    /// A value read from the store does not parse, so the file was changed by something else.
    pub(crate) fn corrupt(what: impl Into<String>) -> Self {
        Self::storage(StorageErrorKind::Corrupt, what)
    }

    pub(crate) fn storage(kind: StorageErrorKind, detail: impl Into<String>) -> Self {
        Self::Storage(StorageError {
            kind,
            detail: detail.into(),
            path: None,
            code: None,
        })
    }

    /// Names the file a storage error is about.
    pub(crate) fn in_file(self, path: &Path) -> Self {
        match self {
            Self::Storage(error) => Self::Storage(StorageError {
                path: Some(error.path.unwrap_or_else(|| path.to_owned())),
                ..error
            }),
            other => other,
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        let code = error.sqlite_error_code();
        let kind = match code {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => return Self::Busy,
            Some(ErrorCode::DiskFull) => StorageErrorKind::Full,
            Some(ErrorCode::ReadOnly) => StorageErrorKind::ReadOnly,
            Some(ErrorCode::CannotOpen | ErrorCode::PermissionDenied) => {
                StorageErrorKind::CannotOpen
            }
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => StorageErrorKind::Corrupt,
            Some(ErrorCode::SystemIoFailure) => StorageErrorKind::Io,
            Some(_) => StorageErrorKind::Other,
            // The remaining errors of the wrapper that a constant statement can run into are about values: a column
            // holds what this crate never writes, or a row is missing.
            None => StorageErrorKind::Corrupt,
        };
        Self::Storage(StorageError {
            kind,
            detail: error.to_string(),
            path: None,
            code,
        })
    }
}
