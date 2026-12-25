"""The exceptions, one per kind of failure."""

from typing import Literal


class MemorydError(Exception):
    """Every failure of the library.

    What a redaction function, a model or a file object of the caller raises is passed on unchanged instead.
    """


class NotFoundError(MemorydError, LookupError):
    """The source, passage, turn or entity does not exist, or no longer exists."""

    kind: Literal["source", "item", "part", "key", "entity", "observation"]
    """What was asked for: a document or conversation, a passage or turn, a piece of one, a turn by its key, an entity, or
    an observation."""
    id: str | None = None
    """The id of the source or entity."""
    reference: str | None = None
    """The reference of the passage or turn."""
    part: int | None = None
    """The piece asked for."""
    conversation: str | None = None
    """The conversation without a turn of this key."""
    key: str | None = None
    """The key of the turn."""
    subject: str | None = None
    """The subject of the observation."""
    relation: str | None = None
    """The relation of the observation."""


class InvalidInputError(MemorydError, ValueError):
    """An argument was rejected before anything was written."""

    field: str
    """The argument at fault as a path, for example ``document.id``."""
    reason: str
    """What is wrong with it."""


class InvalidReferenceError(MemorydError, ValueError):
    """A string is not of the form ``doc:<source>#<n>``, ``turn:<source>#<n>`` or ``entity:<id>``."""

    reference: str
    """The string."""


class SourceKindMismatchError(MemorydError):
    """The source id is already taken by a source of the other kind."""

    id: str
    """The source id."""
    expected: str
    """The kind the call needed."""
    actual: str
    """The kind the store has under that id."""


class ModelMismatchError(MemorydError):
    """A vector comes from another model than the vectors already stored."""

    stored: str
    """The model recorded in the store."""
    given: str
    """The model passed by the caller."""


class DimensionMismatchError(MemorydError):
    """A vector has the wrong number of dimensions."""

    expected: int
    """The dimension recorded in the store."""
    given: int
    """The dimension passed by the caller."""


class RedactionError(MemorydError):
    """The redaction function returned something else than a string. Nothing was stored."""


class ModelError(MemorydError):
    """An embedder or a reranker returned another number of results than expected, or one that is not a number."""


class NotAStoreError(MemorydError):
    """The file is a database, but not one written by memoryd, or it is not a database at all."""

    path: str
    """The file."""


class NewerSchemaError(MemorydError):
    """The file was written by a newer version of memoryd."""

    found: int
    """The version recorded in the file."""
    supported: int
    """The newest version this build can read."""


class NeedsUpgradeError(MemorydError):
    """The file was written by an older version of memoryd, and the store was opened without :attr:`Options.upgrade`."""

    found: int
    """The version recorded in the file. The same as ``supported`` when only the text index has to be built again."""
    supported: int
    """The version this build writes."""


class NotEmptyError(MemorydError):
    """An import needs an empty store."""

    path: str
    """The store."""


class ImportFailedError(MemorydError):
    """A line of an import is malformed or contradicts an earlier one. Nothing was imported."""

    line: int
    """Line number, starting at 1."""
    reason: str
    """What is wrong with it."""


class BusyError(MemorydError):
    """Another connection held the database lock for longer than the busy timeout."""


class TransferError(MemorydError):
    """Reading an import, writing an export or creating a file failed without an exception of a file object."""


class StorageError(MemorydError):
    """The database file could not be read or written."""

    kind: Literal["full", "read_only", "cannot_open", "corrupt", "io", "other"]
    """What to react to: a full disk, a file or folder that cannot be written to, one that cannot be opened, a
    damaged file, a failure of the operating system, or anything else."""
    path: str | None
    """The store, where it is known."""


class ClosedError(MemorydError):
    """The store was closed."""


class CloseInCallError(MemorydError):
    """A function that the store has called tried to close it. The store stays open."""
