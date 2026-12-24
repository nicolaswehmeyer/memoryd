from collections.abc import Iterable, Sequence
from os import PathLike
from typing import Any, Self, final

from _typeshed import SupportsRead, SupportsWrite

from ._types import (
    Conversation,
    Deleted,
    Document,
    Edge,
    Entity,
    EntityInfo,
    Filter,
    HistoryEntry,
    Hit,
    Item,
    Language,
    Mention,
    NeighborQuery,
    Observation,
    Observed,
    Options,
    PassageSizes,
    PassageVector,
    PendingVector,
    Query,
    RelationSpec,
    SourceInfo,
    Stats,
    Stored,
    StoredTurn,
    Turn,
)


def defaults() -> dict[str, Any]:
    """The defaults as they are in JSON."""


@final
class Store:
    """A memory in one file.

    Can be shared between threads: reads run side by side and see the last completed write, writes wait for each
    other, and other Python threads run meanwhile. Several processes may open the same file, as long as they run
    on the same machine. Every write is one transaction; when it fails, nothing of it is stored.

    While a store is open, its last writes are in a second file next to it with the suffix ``-wal``.
    :meth:`backup` makes a complete copy at any time; after the last :meth:`close` the store is a single file
    that can be copied and moved.

    Within one process, use the file of an open store only through this package. Another SQLite, such as the
    module ``sqlite3``, or code that reads the file itself, cancels the file locks when it closes the file and
    can corrupt it. Other processes may read the file with any SQLite.

    :meth:`open` and :meth:`import_` create one. Use it as a context manager or call :meth:`close`.
    """

    @staticmethod
    def open(path: str | PathLike[str], options: Options | None = None) -> Store:
        """Opens the store at ``path``, creating it if there is no file and upgrading it if it is from an older
        version.

        Raises :class:`NewerSchemaError` for a file from a newer version and :class:`NotAStoreError` for any other
        file; neither is changed.
        """

    @staticmethod
    def import_(path: str | PathLike[str], file: SupportsRead[bytes], options: Options | None = None) -> Store:
        """Creates a store at ``path`` from an export, read from a binary file object.

        References, times, languages and vectors stay the same. Raises :class:`NotEmptyError` if there is something
        in the store already, and :class:`ImportFailedError` if the export is damaged or incomplete. Nothing is
        imported then. The redaction of ``options`` applies.
        """

    def export(self, file: SupportsWrite[bytes]) -> None:
        """Writes everything as JSON Lines to a binary file object, from one consistent snapshot.

        :meth:`import_` reads it back.
        """

    def close(self) -> None:
        """Closes the store and reports what goes wrong. Leaving a ``with`` block does the same.

        Waits for calls that are still running in other threads; any other call raises :class:`ClosedError` from now
        on. Closing twice does nothing. When no other process has the store open, everything is in the single
        database file afterwards.
        """

    def __enter__(self) -> Self: ...
    def __exit__(self, *_exception: object) -> None: ...

    def stats(self) -> Stats:
        """Counts and sizes."""

    def set_languages(self, languages: Sequence[Language]) -> None:
        """Changes the languages whose stemming and stop words apply.

        Builds the text index again if they differ.
        """

    def purge(self) -> bool:
        """Empties the write-ahead log, so that text deleted before is in none of the store's files.

        Needed only after a deletion with ``purged`` false. Waits up to ``Options.busy_timeout`` for readers and
        returns false when one was still reading at the end.
        """

    def backup(self, path: str | PathLike[str]) -> None:
        """Writes a copy of the store as it is now to a new file, which :meth:`open` opens like any other.

        Reads and writes go on meanwhile; what is written after the start is not in the copy. The file appears under
        its name when it is complete. Raises :class:`TransferError` if there is a file already.
        """

    def set_passage_sizes(self, sizes: PassageSizes) -> None:
        """Changes the sizes text is split into from now on.

        Stored passages stay as they are; storing a document again splits it anew.
        """

    def put_document(self, document: Document) -> Stored:
        """Stores a document, replacing the one with the same id.

        Passages that did not change keep their reference, their vector and the observations made from them; the
        others are removed with everything derived from them. Storing the same document twice changes nothing.

        The replaced text can stay in the write-ahead log for a while. To be sure that it is gone from the disk, use
        :meth:`delete_source` first.
        """

    def put_documents(self, documents: Iterable[Document]) -> list[Stored]:
        """Stores several documents like :meth:`put_document`, all or none.

        Faster than one call for each, because it is one transaction. Other writers wait until it is done.
        """

    def put_turns(self, conversation: str | Conversation, turns: Iterable[Turn]) -> Stored:
        """Adds turns to the end of a conversation, creating it if needed.

        A string stands for a conversation with that id. A turn with a time that is already stored with the same
        role, author and text is recognised and not added again, so a growing log can be passed as a whole each
        time. Turns without a time are always added.

        The author is searched along with the text, but the name alone does not make a turn a hit.
        """

    def delete_source(self, id: str) -> Deleted:
        """Deletes a document or conversation and everything derived from it.

        That is text, index entries, vectors, the observations made from it and the entities that only existed
        because of them.
        """

    def turns(self, conversation: str) -> list[StoredTurn]:
        """Every turn of a conversation in order."""

    def document(self, id: str) -> Document:
        """A whole document as it is stored, with ``time`` set to its last change.

        Storing it again changes nothing.
        """

    def source(self, id: str) -> SourceInfo:
        """The document or conversation with this id."""

    def sources(self, filter: Filter, limit: int) -> list[SourceInfo]:
        """Documents and conversations that pass the filter, most recently updated first.

        The time limits apply to :attr:`SourceInfo.updated`.
        """

    def search(self, query: Query) -> list[Hit]:
        """Searches documents, conversations and the graph together.

        Returns the best hits first, never more text than :attr:`Query.budget`, and nothing when nothing is good
        enough.
        """

    def open_item(self, reference: str) -> Item:
        """The item with this reference and its neighbours."""

    def put_vectors(self, model: str, vectors: Iterable[PassageVector]) -> None:
        """Stores vectors for passages, replacing the ones they have.

        The first call decides model and dimension; :meth:`clear_vectors` allows others again. All vectors are kept
        in memory from the first search with a vector on, 4 bytes per dimension and passage.

        A search finds a passage by its vector alone only when it says how similar is similar enough, see
        :attr:`Query.min_similarity`.
        """

    def pending_vectors(self, limit: int) -> list[PendingVector]:
        """Passages that have no vector yet, oldest first."""

    def clear_vectors(self) -> int:
        """Removes all vectors, for example to change the model. Returns how many there were."""

    def put_entity(self, entity: Entity) -> None:
        """Stores an entity, replacing name, kind, aliases and attributes of the one with the same id."""

    def observe(self, observations: Iterable[Observation]) -> Observed:
        """Stores observations and updates the edges that follow from them. All or none are stored."""

    def declare_relation(self, spec: RelationSpec) -> None:
        """Declares what a relation means. Applies to existing observations too.

        A relation that was never declared is an event with the default half-life of the library.
        """

    def relations(self) -> list[RelationSpec]:
        """The declared relations by name."""

    def entity(self, id: str) -> EntityInfo:
        """The entity with this id, or the one it was merged into."""

    def entities(self, after: str | None, limit: int) -> list[EntityInfo]:
        """Entities in the order of their ids, starting behind the id ``after``.

        Pass ``None`` for the first page and the last id of a page for the next one. Merged entities are part of the
        one they were merged into.
        """

    def find_entities(self, query: str, limit: int) -> list[EntityInfo]:
        """Entities with a name or alias that has a word starting with the query; exact names first."""

    def link(self, text: str) -> list[Mention]:
        """Entities named in a text. Compares words without case and accents; no model is involved."""

    def neighbors(self, entity: str, query: NeighborQuery | None = None) -> list[Edge]:
        """The facts about an entity, as subject or object, that hold at a time. The strongest come first."""

    def history(self, subject: str, relation: str) -> list[HistoryEntry]:
        """Everything a relation of an entity went through, oldest first, with the observations behind it."""

    def merge(self, keep: str, duplicate: str) -> None:
        """Declares two entities to be the same.

        ``duplicate`` lives on in ``keep``: its names link to it and its facts count for it. :meth:`unmerge` takes
        it back.
        """

    def unmerge(self, duplicate: str) -> None:
        """Makes a merged entity independent again, with the facts that were observed for it."""

    def delete_entity(self, id: str) -> Deleted:
        """Deletes an entity, everything merged into it and every observation about them.

        Text that names it stays; delete its source to remove that.
        """
