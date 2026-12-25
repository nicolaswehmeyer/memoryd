from collections.abc import Iterable, Mapping, Sequence
from os import PathLike
from typing import Any, Self, final

from _typeshed import SupportsRead, SupportsWrite

from ._types import (
    CollectionInfo,
    Context,
    Conversation,
    Deleted,
    Document,
    Edge,
    Embedder,
    Entity,
    EntityInfo,
    Filter,
    Hint,
    HistoryEntry,
    Hit,
    Item,
    Language,
    Mention,
    NeighborQuery,
    Observation,
    Observed,
    Options,
    Origin,
    PassageSizes,
    PassageVector,
    PendingHint,
    PendingVector,
    Query,
    RelationSpec,
    Rendering,
    Reranker,
    SourceInfo,
    Statistics,
    Stats,
    Stored,
    StoredTurn,
    Turn,
    WorkerOptions,
    WorkerStatus,
)


def defaults() -> dict[str, Any]:
    """The defaults as they are in JSON."""

def context_limit(query: Query) -> int | None:
    """The limit of :meth:`Query.for_context`."""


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
        file; neither is changed. A version that is older than an upgraded file refuses it from then on.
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

        Waits for calls that are still running in other threads, each of which ends with its real result; any other
        call raises :class:`ClosedError` from now on. Closing twice does nothing. When no other process has the
        store open, everything is in the single database file afterwards.

        Raises :class:`CloseInCallError` when a function that the store has called closes it: a redaction function,
        a model or a file object. The store stays open. Such a function must not wait for another thread that closes
        the store either: the two would wait for each other forever.
        """

    def __enter__(self) -> Self: ...
    def __exit__(self, *_exception: object) -> None: ...

    def stats(self) -> Stats:
        """Counts and sizes."""

    def set_languages(self, languages: Sequence[Language]) -> None:
        """Changes the languages whose stemming and stop words apply.

        Builds the text index again if they differ.
        """

    def set_typeahead(self, on: bool) -> None:
        """Builds or removes the index that the mode ``"typeahead"`` needs.

        It stays part of the file and up to date with every write. ``docs/decisions.md`` in the repository has what it
        adds to the size of a store and to the time to store.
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
        time. A turn with a :attr:`Turn.key` is recognised by that: when its content is another one, it is replaced and
        keeps its reference, and the text, the vector, the hints and the observations it had are gone. Turns without a
        time and without a key are always added.

        The author is searched along with the text, but the name alone does not make a turn a hit.
        """

    def replace_turns(self, conversation: str | Conversation, turns: Iterable[Turn]) -> Stored:
        """Makes a conversation consist of exactly these turns, creating it if needed.

        For a log that is kept elsewhere and was edited, shortened or rewritten there. Compares the turns in their
        order with the stored ones, by :attr:`Turn.key` where they have one and else by role, author, text and time, if
        one is given. What is the same keeps its reference, its vector, its hints and the observations made from it. A
        turn whose key is known gets its new content under the same reference; when the text is another one, what was
        derived from the old one goes. Stored turns that are not given are deleted.

        References say in which order turns came. So when a new turn stands before stored ones, those behind it are
        stored again under new references. A log that only grows, shrinks or changes in place never comes to that.
        """

    def delete_source(self, id: str) -> Deleted:
        """Deletes a document or conversation and everything derived from it.

        That is text, index entries, vectors, the observations made from it and the entities that only existed
        because of them.
        """

    def delete_turn(self, reference: str) -> Deleted:
        """Deletes a single turn with everything derived from it, as :meth:`delete_source` does for a whole
        conversation.

        The other turns keep their references, and no later turn gets that of the deleted one. A conversation
        without turns stays until it is deleted itself.
        """

    def turns(self, conversation: str) -> list[StoredTurn]:
        """Every turn of a conversation in order."""

    def turn(self, conversation: str, key: str) -> StoredTurn:
        """The turn that was stored with this :attr:`Turn.key`."""

    def document(self, id: str) -> Document:
        """A whole document as it is stored, with ``time`` set to its last change.

        Storing it again changes nothing.
        """

    def source(self, id: str) -> SourceInfo:
        """The document or conversation with this id."""

    def collections(self, filter: Filter) -> list[CollectionInfo]:
        """The collections in use and how many documents and conversations each has, by name."""

    def sources(self, filter: Filter, limit: int) -> list[SourceInfo]:
        """Documents and conversations that pass the filter, most recently updated first.

        The time limits apply to :attr:`SourceInfo.updated`.
        """

    def search(self, query: str | Query) -> list[Hit]:
        """Searches documents, conversations and the graph together.

        Returns the best hits first, never more text than :attr:`Query.budget`, and nothing when nothing is good
        enough. A string stands for a query with that text.
        """

    def search_reranked(self, query: str | Query, reranker: Reranker, depth: int) -> list[Hit]:
        """Like :meth:`search`, with a model that puts the best passages into a new order.

        The reranker gets the text of the query and the first ``depth`` passages that are good enough to be
        returned, in one call, and its scores alone decide their order. Everything behind them stays as it was, and
        so do entities. Then the budget is filled. A reranker finds nothing new: raise ``depth`` to let it look
        further down, at a cost in proportion. The same input should give the same scores, or two equal searches can
        differ. A turn has its author in front, as in :attr:`PendingVector.text_to_embed`.

        What the reranker raises is passed on unchanged. Raises :class:`ModelError` when it returns another number
        of scores than it got passages, or one that is not a number. It runs while the search is reading, so a
        deletion meanwhile reports ``purged`` false.
        """

    def context(self, query: str | Query) -> Context:
        """Searches and writes the hits as text for a prompt, see :meth:`render`.

        The budget of the query is that of the text, everything that is added to the hits included.
        """

    def render(self, hits: Iterable[Hit], rendering: Rendering | None = None) -> Context:
        """Writes hits as text for a prompt.

        The hits stand below the conversation and the day, or the document, they come from, the oldest first. Each
        turn has its speaker. Where a turn says something like ``last week``, the days it means follow in brackets,
        counted from the day it was said; words that can mean different days are left as they are. The stored text
        is not changed.

        The hits are taken in their order until the budget is used up, and the last one is cut at a sentence end. So
        search with :meth:`Query.for_context` before this, or call :meth:`context`, which does both.
        """

    def open_item(self, reference: str) -> Item:
        """The item with this reference and its neighbours."""

    def put_hints(self, hints: Iterable[Hint]) -> int:
        """Attaches text that is searched and never returned to passages, turns or sources, all or none.

        Replaces the hints a target has. Returns how many were not stored like this already.

        References and passages stay as they are. The hints of a passage or a turn go with its text: when the document
        is stored again with another text in this place, when the turn is replaced, or when it is deleted. Those of a
        source stay until the source is deleted. An entity has :attr:`Entity.aliases` instead.
        """

    def delete_hints(self, targets: Iterable[Origin]) -> Deleted:
        """Removes the hints of these targets, which are pending again then. Targets without hints are left alone."""

    def hint(self, target: Origin) -> str | None:
        """The hints of a passage, a turn or a source; ``None`` when it has none."""

    def pending_hints(self, filter: Filter, limit: int) -> list[PendingHint]:
        """Passages and turns without hints of their own that pass the filter, those of the oldest sources first.

        For a caller who writes hints in the background: ask for a few, store something for each, and go on until there
        are none.
        """

    def put_vectors(self, model: str, vectors: Iterable[PassageVector]) -> None:
        """Stores vectors for passages, replacing the ones they have.

        The first call decides model and dimension; :meth:`clear_vectors` allows others again. All vectors are kept
        in memory from the first search with a vector on, 4 bytes per dimension and passage.

        Embed :attr:`PendingVector.text_to_embed`, which has the author of a turn in front of what they said;
        :meth:`embed_pending` does all of this. In mode ``"ask"`` the nearest passages are then found without a word
        in common. A strict search finds nothing by its vector alone until somebody says how similar is similar
        enough, see :meth:`set_min_similarity`.
        """

    def pending_vectors(self, limit: int) -> list[PendingVector]:
        """Passages that have no vector yet, oldest first.

        A passage is also listed when it has one and what was embedded has changed since: the author of a turn, or its
        hints with :attr:`Options.embed_hints`.
        """

    def embed_pending(self, embedder: Embedder) -> int:
        """Gives every passage without a vector one, and returns how many there were.

        The embedder gets the texts of :attr:`PendingVector.text_to_embed` in batches. It runs outside of any
        transaction, so other reads and writes go on, and what was done before an error stays. A passage that changes
        while the embedder reads it is embedded again. What the embedder raises is passed on unchanged. Raises
        :class:`ModelError` when it returns another number of vectors than it got texts.

        An :class:`EmbeddingWorker` does this in the background.
        """

    def vector_model(self) -> str | None:
        """The model the stored vectors come from; ``None`` while there are none."""

    def set_min_similarity(self, similarity: float | None) -> None:
        """Records the cosine similarity from which a vector alone is enough in mode ``"inject"``.

        It applies to queries that do not say it themselves. ``None`` removes it; then only words and facts are
        enough there. The value belongs to the embedding model: unrelated texts have a similarity of 0.1 with one
        and 0.7 with another. Choose it so that questions the store knows nothing about stay below it. It is kept
        with the vectors, exported with them, and forgotten with the last one.
        """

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

    def delete_observation(self, observation: Observation) -> Deleted:
        """Deletes one observation, and with it the entities that only existed because of it.

        What the others say about the same fact stays, and a state that this one had ended goes on. The observation
        has to be the stored one in every field, as :meth:`history` returns it.
        """

    def delete_entity(self, id: str) -> Deleted:
        """Deletes an entity, everything merged into it and every observation about them.

        Text that names it stays; delete its source to remove that.
        """


@final
class Federation:
    """Several open stores that are searched as one.

    ``stores`` has them by the name their hits have in :attr:`Hit.store`. Between equally good hits the store that comes
    first wins. ``statistics`` says what the stores may learn from each other, see :data:`Statistics`.

    Each store stays a file of its own and is only read; the caller closes it. The limits of a :class:`Query` count for
    the whole result: the budget is spent in the order of the merged list, whichever store a hit is from. The filter and
    the thresholds apply in every store, with the similarity each has set for its model, see
    :meth:`Store.set_min_similarity`. :attr:`Query.per_source` counts per store, because the same id can stand for two
    parts of a conversation, and the turns beside a hit are looked for in its own store.

    Can be shared between threads. A search raises :class:`ClosedError` when one of the stores is closed; a store that is
    closed during a search waits for its end.
    """

    def __new__(cls, stores: Mapping[str, Store], *, statistics: Statistics | None = None) -> Self: ...

    def search(self, query: str | Query) -> list[Hit]:
        """Searches every store and merges the hits into one list, the best first. See :meth:`Store.search`.

        Raises what :meth:`Store.search` raises, from whichever store has it; there is no partial result. Raises
        :class:`InvalidInputError` when a store is there twice, and for the statistics ``"shared"`` between stores with
        different languages, and :class:`ModelMismatchError` when the query has a vector and the stores have vectors of
        different models.
        """

    def search_reranked(self, query: str | Query, reranker: Reranker, depth: int) -> list[Hit]:
        """Like :meth:`search`, with a model that puts the best passages of all stores into a new order. See
        :meth:`Store.search_reranked`.
        """

    def context(self, query: str | Query) -> Context:
        """Searches and writes the hits as text for a prompt, see :meth:`Store.context`.

        What is from different stores stands below different headings, which name the store.
        """

    def render(self, hits: Iterable[Hit], rendering: Rendering | None = None) -> Context:
        """Writes hits as text for a prompt, see :meth:`Store.render`."""


@final
class EmbeddingWorker:
    """A thread that gives new text its vectors.

    Storing text only writes it. The worker notices a write of the same :class:`Store`, and after a while those of other
    processes, and embeds what is pending in small steps. Until then the text is found by its words. When the model fails,
    it tries again later.

    :meth:`start` creates one. It ends after the step it is in when it is stopped, when the block it is the context
    manager of ends, when nothing refers to it any more, when the store is closed, and when the interpreter exits.
    """

    @staticmethod
    def start(store: Store, embedder: Embedder, options: WorkerOptions | None = None) -> EmbeddingWorker:
        """Starts with what is pending now.

        The embedder is called in a thread of its own. Two workers on one store do some work twice and no harm.
        """

    def status(self) -> WorkerStatus:
        """What it has done so far."""

    def wait_until_idle(self, patience: float) -> bool:
        """Waits until everything that is stored now has a vector.

        Returns false after ``patience``, in seconds, or as soon as the worker is stopped or has ended.
        """

    def stop(self) -> WorkerStatus:
        """Ends the thread after the step it is in, waits for that, and returns what it has done.

        Whoever waits for the worker stops waiting. Stopping twice does nothing more.

        An embedder that stops its own worker does not wait. It must not wait for another thread that stops the worker
        either: the two would wait for each other forever.
        """

    def __enter__(self) -> Self: ...
    def __exit__(self, *_exception: object) -> None: ...
