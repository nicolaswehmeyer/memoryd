"""The interface of the open-source ``Memory`` and ``AsyncMemory`` of mem0 2.x.

``from memoryd.compat.mem0 import Memory`` replaces ``from mem0 import Memory``. No model is called unless the caller
passes one: messages are stored word for word apart from redacted secrets, one memory for each, and a search matches
words. An ``extractor`` makes something else of the messages, and an ``embedder`` adds the search by meaning.
"""

from __future__ import annotations

import asyncio
import inspect
import os
import threading
import uuid
import warnings
from collections.abc import Awaitable, Callable, Iterable, Mapping, Sequence
from dataclasses import dataclass, replace
from contextvars import ContextVar
from datetime import date, datetime, timezone
from hashlib import md5
from typing import Any, Final, Protocol, Self, TypeAlias, TypeVar
from urllib.parse import unquote
from weakref import WeakKeyDictionary

from .. import _documents
from .._conditions import COMPARISONS
from .._errors import CloseInCallError, ClosedError, NotFoundError, SourceKindMismatchError
from .._native import Store
from .._types import Conversation, Document, Embedder, Filter, Hit, Options, Query, SourceInfo, Turn
from ._errors import UnsupportedError

__all__ = ["AsyncEmbedder", "AsyncExtractor", "AsyncMemory", "Extractor", "Memory", "Messages", "UnsupportedError"]

Messages: TypeAlias = str | Mapping[str, Any] | Sequence[Mapping[str, Any]]
"""One text of the user, one message, or a list of them, each with ``role`` and ``content``."""

Extractor: TypeAlias = Callable[[list[dict[str, Any]]], Iterable[str]]
"""Gets the messages of one ``add`` without those of the role ``system``, and returns the memories to store."""

AsyncExtractor: TypeAlias = Callable[[list[dict[str, Any]]], Iterable[str] | Awaitable[Iterable[str]]]
"""Like :data:`Extractor`, and may be a coroutine function."""


class AsyncEmbedder(Protocol):
    """Like :class:`memoryd.Embedder`, and its methods may be coroutine functions."""

    @property
    def model(self) -> str:
        """Its name, with everything that changes its vectors, such as a revision."""

    def embed_passages(self, texts: list[str], /) -> Any:
        """A vector for each text, in the same order."""

    def embed_query(self, text: str, /) -> Any:
        """The vector of a question."""


_Payload: TypeAlias = Mapping[str, Any]
_Condition: TypeAlias = Callable[[_Payload], bool]

_Function = TypeVar("_Function")

_ROOT: Final = "mem0"
_SCOPES: Final = ("user_id", "agent_id", "run_id")
_IDENTITY: Final = frozenset({*_SCOPES, "actor_id"})
_PROMOTED: Final = ("user_id", "agent_id", "run_id", "actor_id", "role", "expiration_date")
_STATE: Final = "_memoryd"
"""The field of a record that belongs to this module. The others are what mem0 has beside the text of a memory."""
_RESERVED: Final = frozenset({*_PROMOTED, "created_at", "updated_at", _STATE})
_THRESHOLD: Final = 0.1
_UNSET: Final[Any] = object()
_EMBEDDING_FOR: Final[ContextVar[tuple[AsyncMemory, ...]]] = ContextVar("_EMBEDDING_FOR", default=())
"""The memories whose embedder the running coroutine is part of."""


class Memory:
    """The memories of any number of users, agents and runs in one store.

    ``path`` is the file, by default the environment variable ``MEMORYD_STORE`` or ``memory.db`` in the current folder.
    Close it with :meth:`close`, or use it as a context manager. It can be shared between threads.
    """

    def __init__(
        self,
        path: str | os.PathLike[str] | None = None,
        *,
        extractor: Extractor | None = None,
        embedder: Embedder | None = None,
        options: Options | None = None,
    ) -> None:
        self._engine = _Engine(path, options)
        self._extractor = extractor
        self._embedder = embedder
        # One after the other, so that no text is embedded twice.
        self._embedding = threading.Lock()

    @classmethod
    def from_config(cls, config_dict: Mapping[str, Any]) -> Self:
        """Takes ``path``, ``extractor``, ``embedder`` and ``options``, the arguments of the constructor.

        Raises :class:`UnsupportedError` for the settings of mem0, which choose models and databases.
        """
        return cls(**_config(config_dict))

    @property
    def store(self) -> Store:
        """The store behind this memory, for everything mem0 has no method for."""
        return self._engine.store

    def add(
        self,
        messages: Messages,
        *,
        user_id: str | None = None,
        agent_id: str | None = None,
        run_id: str | None = None,
        metadata: Mapping[str, Any] | None = None,
        timestamp: Any = None,
        expiration_date: str | date | None = None,
        infer: bool | None = None,
        memory_type: str | None = None,
        prompt: str | None = None,
    ) -> dict[str, Any]:
        """Stores messages under at least one of the three ids.

        With an extractor its texts become the memories, and the messages are kept as a conversation of the store.
        Without one, or with ``infer=False``, every message becomes a memory as it is. ``infer=True`` insists on an
        extractor. Messages of the role ``system`` are left out.

        Returns ``{"results": [{"id", "memory", "event": "ADD"}]}``, for stored messages also with ``actor_id`` and
        ``role``.
        """
        _refuse(timestamp=timestamp, memory_type=memory_type, prompt=prompt)
        addition = _Addition.of(messages, user_id, agent_id, run_id, metadata, expiration_date)
        extractor = _chosen(self._extractor, infer)
        if extractor is None or not addition.messages:
            result = self._engine.add_messages(addition)
        else:
            result = self._engine.add_texts(addition, extractor(addition.messages))
        self._embed()
        return result

    def search(
        self,
        query: str,
        *,
        top_k: int = 20,
        filters: Mapping[str, Any] | None = None,
        threshold: float | None = 0.1,
        rerank: bool = False,
        explain: bool = False,
        reference_date: Any = None,
        show_expired: bool = False,
        **kwargs: Any,
    ) -> dict[str, Any]:
        """Searches the memories that pass ``filters``, which need at least one of the three ids. The best come first.

        ``score`` is the share of the query's words a memory has, from 0 to 1, where rare words weigh more. With an
        embedder it is the cosine similarity if that is higher. ``threshold`` is the lowest that counts. The order also
        depends on other things, so the scores need not fall from one result to the next.

        Without an embedder a question can share no word with any memory. Then the memories changed most recently are
        returned with the score 0, unless ``threshold`` is raised above its default. ``rerank`` changes nothing, as in
        mem0 without a reranker. ``explain`` adds the scores of memoryd as ``score_details``.
        """
        _refuse(reference_date=reference_date)
        _refuse_keywords("search", kwargs)
        search = _Search.of(query, top_k, filters, threshold, explain, show_expired)
        vector = None if self._embedder is None else self._embedder.embed_query(query)
        return self._engine.search(search, vector)

    def get(self, memory_id: str) -> dict[str, Any] | None:
        """One memory, or ``None`` if there is none with this id."""
        return self._engine.get(memory_id)

    def get_all(
        self,
        *,
        filters: Mapping[str, Any] | None = None,
        top_k: int = 20,
        show_expired: bool = False,
        **kwargs: Any,
    ) -> dict[str, Any]:
        """The memories that pass ``filters``, most recently changed first."""
        _refuse_keywords("get_all", kwargs)
        return self._engine.get_all(filters, top_k, show_expired)

    def update(
        self,
        memory_id: str,
        text: str | None = None,
        metadata: Mapping[str, Any] | None = None,
        expiration_date: str | date | None = _UNSET,
        data: str | None = None,
    ) -> dict[str, str]:
        """Replaces the text of a memory, adds to its metadata, or sets and clears its expiration date."""
        result = self._engine.update(memory_id, text, metadata, expiration_date, data)
        self._embed()
        return result

    def delete(self, memory_id: str) -> dict[str, str]:
        """Deletes a memory with its history. Its text is removed from the file."""
        return self._engine.delete(memory_id)

    def delete_all(
        self, user_id: str | None = None, agent_id: str | None = None, run_id: str | None = None
    ) -> dict[str, str]:
        """Deletes every memory that has all the given ids, and the messages an extractor got for them."""
        return self._engine.delete_all(user_id, agent_id, run_id)

    def history(self, memory_id: str) -> list[dict[str, Any]]:
        """Every version of a memory, oldest first. Empty once the memory is deleted."""
        return self._engine.history(memory_id)

    def reset(self) -> None:
        """Deletes everything this interface has stored. Whatever else is in the store stays."""
        self._engine.reset()

    def close(self) -> None:
        """Closes the store."""
        self._engine.store.close()

    def _embed(self) -> None:
        if self._embedder is not None:
            with self._embedding:
                self.store.embed_pending(self._embedder)

    def __enter__(self) -> Self:
        return self

    def __exit__(self, *_exception: object) -> None:
        self.close()


class AsyncMemory:
    """:class:`Memory` for asyncio. Every call runs in a thread, so the event loop goes on.

    The extractor and the methods of the embedder may be coroutine functions. Any others run in a thread too.
    """

    def __init__(
        self,
        path: str | os.PathLike[str] | None = None,
        *,
        extractor: AsyncExtractor | None = None,
        embedder: AsyncEmbedder | None = None,
        options: Options | None = None,
    ) -> None:
        self._engine = _Engine(path, options)
        self._extractor = extractor
        self._embedder = embedder
        # One after the other, so that no text is embedded twice. A lock belongs to one event loop.
        self._embedding: WeakKeyDictionary[asyncio.AbstractEventLoop, asyncio.Lock] = WeakKeyDictionary()
        # The event loops that a thread needs for the embedder before the store can be closed.
        self._needed: list[asyncio.AbstractEventLoop] = []
        self._closing = False
        self._state = threading.Lock()

    @classmethod
    def from_config(cls, config_dict: Mapping[str, Any]) -> Self:
        """See :meth:`Memory.from_config`."""
        return cls(**_config(config_dict))

    @property
    def store(self) -> Store:
        """The store behind this memory, for everything mem0 has no method for."""
        return self._engine.store

    async def add(
        self,
        messages: Messages,
        *,
        user_id: str | None = None,
        agent_id: str | None = None,
        run_id: str | None = None,
        metadata: Mapping[str, Any] | None = None,
        timestamp: Any = None,
        expiration_date: str | date | None = None,
        infer: bool | None = None,
        memory_type: str | None = None,
        prompt: str | None = None,
    ) -> dict[str, Any]:
        """See :meth:`Memory.add`."""
        _refuse(timestamp=timestamp, memory_type=memory_type, prompt=prompt)
        addition = _Addition.of(messages, user_id, agent_id, run_id, metadata, expiration_date)
        extractor = _chosen(self._extractor, infer)
        if extractor is None or not addition.messages:
            result = await asyncio.to_thread(self._engine.add_messages, addition)
        else:
            texts = await _awaited(extractor, addition.messages)
            result = await asyncio.to_thread(self._engine.add_texts, addition, texts)
        await self._embed()
        return result

    async def search(
        self,
        query: str,
        *,
        top_k: int = 20,
        filters: Mapping[str, Any] | None = None,
        threshold: float | None = 0.1,
        rerank: bool = False,
        explain: bool = False,
        reference_date: Any = None,
        show_expired: bool = False,
        **kwargs: Any,
    ) -> dict[str, Any]:
        """See :meth:`Memory.search`."""
        _refuse(reference_date=reference_date)
        _refuse_keywords("search", kwargs)
        search = _Search.of(query, top_k, filters, threshold, explain, show_expired)
        vector = None if self._embedder is None else await _awaited(self._embedder.embed_query, query)
        return await asyncio.to_thread(self._engine.search, search, vector)

    async def get(self, memory_id: str) -> dict[str, Any] | None:
        """See :meth:`Memory.get`."""
        return await asyncio.to_thread(self._engine.get, memory_id)

    async def get_all(
        self,
        *,
        filters: Mapping[str, Any] | None = None,
        top_k: int = 20,
        show_expired: bool = False,
        **kwargs: Any,
    ) -> dict[str, Any]:
        """See :meth:`Memory.get_all`."""
        _refuse_keywords("get_all", kwargs)
        return await asyncio.to_thread(self._engine.get_all, filters, top_k, show_expired)

    async def update(
        self,
        memory_id: str,
        text: str | None = None,
        metadata: Mapping[str, Any] | None = None,
        expiration_date: str | date | None = _UNSET,
        data: str | None = None,
    ) -> dict[str, str]:
        """See :meth:`Memory.update`."""
        result = await asyncio.to_thread(self._engine.update, memory_id, text, metadata, expiration_date, data)
        await self._embed()
        return result

    async def delete(self, memory_id: str) -> dict[str, str]:
        """See :meth:`Memory.delete`."""
        return await asyncio.to_thread(self._engine.delete, memory_id)

    async def delete_all(
        self, user_id: str | None = None, agent_id: str | None = None, run_id: str | None = None
    ) -> dict[str, str]:
        """See :meth:`Memory.delete_all`."""
        return await asyncio.to_thread(self._engine.delete_all, user_id, agent_id, run_id)

    async def history(self, memory_id: str) -> list[dict[str, Any]]:
        """See :meth:`Memory.history`."""
        return await asyncio.to_thread(self._engine.history, memory_id)

    async def reset(self) -> None:
        """See :meth:`Memory.reset`."""
        await asyncio.to_thread(self._engine.reset)

    def close(self) -> None:
        """Closes the store. Not a coroutine, as in mem0.

        Waits for calls that are still running. In the event loop it cannot wait for an embedder that needs the same
        loop, and raises ``RuntimeError``: await the calls before, or leave an ``async with`` block, which waits without
        blocking the loop. An embedder that closes the memory it works for gets :class:`memoryd.CloseInCallError`.
        """
        if self in _EMBEDDING_FOR.get():
            raise CloseInCallError("the memory cannot be closed by its own embedder")
        with self._state:
            if _running_loop() in self._needed:
                raise RuntimeError(
                    "close() would block the event loop that a running call needs for its embedder: "
                    "await the call before, or use `async with`"
                )
            self._closing = True
        try:
            self._engine.store.close()
        except CloseInCallError:
            self._closing = False
            raise

    async def _embed(self) -> None:
        if self._embedder is not None:
            loop = asyncio.get_running_loop()
            async with self._embedding.setdefault(loop, asyncio.Lock()):
                await asyncio.to_thread(self._embed_in_thread, self._embedder, loop)

    def _embed_in_thread(self, embedder: AsyncEmbedder, loop: asyncio.AbstractEventLoop) -> None:
        with self._state:
            if self._closing:
                raise ClosedError("the store is closed")
            self._needed.append(loop)
        try:
            self.store.embed_pending(_InThread(self, embedder, loop))
        finally:
            with self._state:
                self._needed.remove(loop)

    async def __aenter__(self) -> Self:
        return self

    async def __aexit__(self, *_exception: object) -> None:
        # In a thread, because running calls may need the event loop to end.
        await asyncio.to_thread(self.close)


def _running_loop() -> asyncio.AbstractEventLoop | None:
    try:
        return asyncio.get_running_loop()
    except RuntimeError:
        return None


async def _awaited(function: Callable[..., Any], argument: Any) -> Any:
    """Calls a function in a thread, and awaits what it returns if it is a coroutine function."""
    result = await asyncio.to_thread(function, argument)
    return await result if inspect.isawaitable(result) else result


class _InThread:
    """An asynchronous embedder for the thread in which the store works, while its coroutines run in the event loop."""

    def __init__(self, memory: AsyncMemory, embedder: AsyncEmbedder, loop: asyncio.AbstractEventLoop) -> None:
        self.model = embedder.model
        self.min_similarity = getattr(embedder, "min_similarity", None)
        self._memory = memory
        self._embedder = embedder
        self._loop = loop

    def embed_passages(self, texts: list[str]) -> Any:
        return self._finished(self._embedder.embed_passages(texts))

    def embed_query(self, text: str) -> Any:
        return self._finished(self._embedder.embed_query(text))

    def _finished(self, result: Any) -> Any:
        async def finish() -> Any:
            _EMBEDDING_FOR.set((*_EMBEDDING_FOR.get(), self._memory))
            return await result

        if not inspect.isawaitable(result):
            return result
        return asyncio.run_coroutine_threadsafe(finish(), self._loop).result()


@dataclass(frozen=True)
class _Addition:
    """The checked arguments of one ``add``."""

    messages: list[dict[str, Any]]
    scope: dict[str, str]
    metadata: dict[str, Any]
    expiration_date: str | None

    @classmethod
    def of(
        cls,
        messages: Messages,
        user_id: str | None,
        agent_id: str | None,
        run_id: str | None,
        metadata: Mapping[str, Any] | None,
        expiration_date: str | date | None,
    ) -> _Addition:
        scope = _scope(user_id=user_id, agent_id=agent_id, run_id=run_id)
        if not scope:
            raise ValueError("At least one of 'user_id', 'agent_id', or 'run_id' must be provided.")
        return cls(_messages(messages), scope, _own(metadata), _expiration(expiration_date))


@dataclass(frozen=True)
class _Search:
    """The checked arguments of one ``search``."""

    query: str
    top_k: int
    selection: _Selection
    threshold: float
    explain: bool

    @classmethod
    def of(
        cls,
        query: str,
        top_k: int,
        filters: Mapping[str, Any] | None,
        threshold: float | None,
        explain: bool,
        show_expired: bool,
    ) -> _Search:
        _check_top_k(top_k)
        threshold = _THRESHOLD if threshold is None else threshold
        if not isinstance(threshold, (int, float)):
            raise ValueError("threshold must be a valid number")
        if not 0 <= threshold <= 1:
            raise ValueError(f"Invalid threshold: {threshold}. Must be between 0 and 1 (inclusive).")
        if not isinstance(query, str) or not query.strip():
            raise ValueError("Invalid query: must be a non-empty string.")
        return cls(query, top_k, _Selection.of(filters, show_expired), threshold, explain)


@dataclass(frozen=True)
class _Selection:
    """The memories that pass the filters of mem0."""

    scope: dict[str, str]
    metadata: dict[str, str]
    """The conditions that the store can check itself."""
    accept: Callable[[_Payload, str | None], bool]
    """All conditions except for the scope, for the metadata and the collection of a document."""

    @classmethod
    def of(cls, filters: Mapping[str, Any] | None, show_expired: bool) -> _Selection:
        filters = dict(filters or {})
        scope = _scope(**{name: filters.pop(name, None) for name in _SCOPES})
        if not scope:
            raise ValueError(
                "filters must contain at least one of: user_id, agent_id, run_id. Example: filters={'user_id': 'u1'}"
            )
        if "*" in scope.values():
            raise UnsupportedError("'*' is not supported for user_id, agent_id and run_id: name the scope to search")
        matches = _compile(filters)
        today = datetime.now(timezone.utc).date().isoformat()

        def accept(record: _Payload, collection: str | None) -> bool:
            if not show_expired and (record.get("expiration_date") or today) < today:
                return False
            return matches({**record, **_scope_of(collection)})

        # Only texts are equal in the store and in Python alike: 1 and 1.0 are not.
        metadata = {key: value for key, value in filters.items() if isinstance(value, str) and value != "*"}
        return cls(scope, metadata, accept)


class _Engine:
    """The mapping. A memory is a document with a random id, and its scope is its collection, with a level for each id.

    The scope is not taken from the metadata, because the redaction of the store could have changed it there.
    """

    def __init__(self, path: str | os.PathLike[str] | None, options: Options | None) -> None:
        self.store = Store.open(path or os.environ.get("MEMORYD_STORE") or "memory.db", options)
        # An update reads the memory it replaces. Without this, it could undo a deletion.
        self._changing = threading.Lock()

    def add_messages(self, addition: _Addition) -> dict[str, Any]:
        documents = []
        for message in addition.messages:
            details = {"role": message["role"]}
            if message.get("name"):
                details["actor_id"] = message["name"]
            documents.append(_new(message["content"], addition, details))
        results = self._store_new(addition, documents)
        for result, document in zip(results, documents, strict=True):
            result["actor_id"] = document.metadata.get("actor_id")
            result["role"] = document.metadata["role"]
        return {"results": results}

    def add_texts(self, addition: _Addition, texts: Iterable[str]) -> dict[str, Any]:
        texts = list(texts)
        now = datetime.now(timezone.utc)
        conversation = Conversation(
            f"{_ROOT}/messages/{uuid.uuid4()}", collection=_collection("messages", addition.scope)
        )
        turns = [
            Turn(message["role"], message["content"], author=message.get("name"), time=now)
            for message in addition.messages
        ]
        self.store.put_turns(conversation, turns)
        documents = [_new(text, addition, {}, messages=conversation.id) for text in texts]
        return {"results": self._store_new(addition, documents)}

    def search(self, search: _Search, vector: Any) -> dict[str, Any]:
        selection = search.selection
        filter = self._filter("items", selection.scope, selection.metadata)
        hits: list[Hit] = []
        if filter is not None:
            query = Query(
                search.query,
                vector=vector,
                filter=filter,
                min_evidence=search.threshold,
                min_similarity=search.threshold,
            )
            hits = _documents.search(
                self.store, query, search.top_k, lambda hit: selection.accept(hit.source_metadata, hit.collection)
            )
        results = []
        for hit in hits:
            scores = hit.scores
            details = {
                "fused": scores.fused,
                "evidence": scores.evidence,
                "similarity": scores.similarity,
                "confidence": scores.confidence,
            }
            score = max(scores.evidence or 0.0, scores.similarity or 0.0)
            result = self._result(hit.source or "", score, details, search.explain)
            if result is not None:
                results.append(result)
        if results or vector is not None or search.threshold > _THRESHOLD:
            return {"results": results}
        nothing = {"fused": 0.0, "evidence": None, "similarity": None, "confidence": None}
        recent = (self._result(info.id, 0.0, nothing, search.explain) for info in self._select(selection)[: search.top_k])
        return {"results": [result for result in recent if result is not None]}

    def get(self, memory_id: str) -> dict[str, Any] | None:
        document = self._document(memory_id)
        return None if document is None else {**_item(document), "score": None}

    def get_all(self, filters: Mapping[str, Any] | None, top_k: int, show_expired: bool) -> dict[str, Any]:
        _check_top_k(top_k)
        documents = (self._document(info.id) for info in self._select(_Selection.of(filters, show_expired))[:top_k])
        return {"results": [_item(document) for document in documents if document is not None]}

    def update(
        self,
        memory_id: str,
        text: str | None,
        metadata: Mapping[str, Any] | None,
        expiration_date: str | date | None,
        data: str | None,
    ) -> dict[str, str]:
        if data is not None:
            warnings.warn("the argument `data` of update() is deprecated, use `text`", DeprecationWarning, stacklevel=3)
            text = data if text is None else text
        if text is None and metadata is None and expiration_date is _UNSET:
            raise ValueError("At least one of text, metadata, or expiration_date must be provided.")
        changes = {} if expiration_date is _UNSET else {"expiration_date": _expiration(expiration_date)}
        with self._changing:
            document = self._existing(memory_id)
            record = document.metadata
            now = datetime.now(timezone.utc)
            changed = {
                **record,
                **_own(metadata),
                **changes,
                "updated_at": now.isoformat(),
                _STATE: {
                    **record[_STATE],
                    "version": str(uuid.uuid4()),
                    "versions": [*record[_STATE]["versions"], _version(document)],
                },
            }
            text = document.text if text is None else text
            self.store.put_document(replace(document, text=text, time=now, metadata=changed))
        return {"message": "Memory updated successfully!"}

    def delete(self, memory_id: str) -> dict[str, str]:
        with self._changing:
            _documents.delete(self.store, self._existing(memory_id).id)
        return {"message": "Memory deleted successfully!"}

    def delete_all(self, user_id: str | None, agent_id: str | None, run_id: str | None) -> dict[str, str]:
        scope = _scope(user_id=user_id, agent_id=agent_id, run_id=run_id)
        if not scope:
            raise ValueError(
                "At least one filter is required to delete all memories. "
                "If you want to delete all memories, use the `reset()` method."
            )
        with self._changing:
            for kind in ("items", "messages"):
                filter = self._filter(kind, scope)
                for source in [] if filter is None else self.store.sources(filter, _documents.UNLIMITED):
                    _documents.delete(self.store, source.id)
        return {"message": "Memories deleted successfully!"}

    def history(self, memory_id: str) -> list[dict[str, Any]]:
        document = self._document(memory_id)
        if document is None:
            return []
        record = document.metadata
        rows: list[dict[str, Any]] = []
        for version in [*record[_STATE]["versions"], _version(document)]:
            rows.append(
                {
                    "id": version["id"],
                    "memory_id": document.id,
                    "old_memory": rows[-1]["new_memory"] if rows else None,
                    "new_memory": version["memory"],
                    "event": "UPDATE" if rows else "ADD",
                    "created_at": record["created_at"],
                    "updated_at": version["updated_at"],
                    "is_deleted": False,
                    "actor_id": record.get("actor_id"),
                    "role": record.get("role"),
                }
            )
        return rows

    def reset(self) -> None:
        with self._changing:
            _documents.clear(self.store, _ROOT)

    def _store_new(self, addition: _Addition, documents: list[Document]) -> list[dict[str, Any]]:
        if not documents:
            return []
        stored = self.store.put_documents(documents)
        return [
            {
                "id": document.id,
                "memory": self.store.document(document.id).text if result.redacted else document.text,
                "event": "ADD",
            }
            for document, result in zip(documents, stored, strict=True)
        ]

    def _document(self, memory_id: str) -> Document | None:
        try:
            document = self.store.document(str(memory_id))
        except (NotFoundError, SourceKindMismatchError):
            return None
        # Anything else in the store is no memory, even if its id is known.
        return document if (document.collection or "").startswith(f"{_ROOT}/items/") else None

    def _existing(self, memory_id: str) -> Document:
        document = self._document(memory_id)
        if document is None:
            raise ValueError(f"Memory with id {memory_id} not found")
        return document

    def _select(self, selection: _Selection) -> list[SourceInfo]:
        """The selected memories, most recently changed first."""
        filter = self._filter("items", selection.scope, selection.metadata)
        sources = [] if filter is None else self.store.sources(filter, _documents.UNLIMITED)
        return [info for info in sources if selection.accept(info.metadata, info.collection)]

    def _filter(self, kind: str, scope: _Payload, metadata: _Payload | None = None) -> Filter | None:
        """Lets through what has all the ids of a scope, or ``None`` if there is nothing."""
        named = [name for name in _SCOPES if name in scope]
        # A collection has its levels in a fixed order, so the ids the scope starts with are a prefix of it.
        first = {name: scope[name] for name, known in zip(_SCOPES, named, strict=False) if name == known}
        below = Filter(collection_prefixes=[_collection(kind, first)], metadata=metadata or {})
        if len(first) == len(named):
            return below
        levels = set(_levels(scope))
        collections = self.store.collections(Filter(collection_prefixes=below.collection_prefixes))
        matching = [info.name for info in collections if levels <= set(info.name.split("/"))]
        return replace(below, collections=matching, collection_prefixes=()) if matching else None

    def _result(
        self, memory_id: str, score: float, details: dict[str, Any], explain: bool
    ) -> dict[str, Any] | None:
        document = self._document(memory_id)
        if document is None:
            return None
        result = {**_item(document), "score": score}
        return {**result, "score_details": details} if explain else result


def _new(text: str, addition: _Addition, details: _Payload, messages: str | None = None) -> Document:
    now = datetime.now(timezone.utc)
    state: dict[str, Any] = {"version": str(uuid.uuid4()), "versions": []}
    if messages is not None:
        state["messages"] = messages
    record = {
        **addition.metadata,
        **details,
        "created_at": now.isoformat(),
        "updated_at": now.isoformat(),
        _STATE: state,
    }
    if addition.expiration_date is not None:
        record["expiration_date"] = addition.expiration_date
    collection = _collection("items", addition.scope)
    return Document(str(uuid.uuid4()), text, collection=collection, time=now, metadata=record)


def _version(document: Document) -> dict[str, Any]:
    record = document.metadata
    return {"id": record[_STATE]["version"], "memory": document.text, "updated_at": record["updated_at"]}


def _item(document: Document) -> dict[str, Any]:
    record = {**document.metadata, **_scope_of(document.collection)}
    return {
        "id": document.id,
        "memory": document.text,
        "hash": md5(document.text.encode(), usedforsecurity=False).hexdigest(),
        "metadata": {key: value for key, value in record.items() if key not in _RESERVED} or None,
        **{key: record[key] for key in ("created_at", "updated_at", *_PROMOTED) if key in record},
    }


def _levels(scope: _Payload) -> list[str]:
    return [f"{name}={_documents.escape(scope[name])}" for name in _SCOPES if name in scope]


def _collection(kind: str, scope: _Payload) -> str:
    return "/".join([_ROOT, kind, *_levels(scope)])


def _scope_of(collection: str | None) -> dict[str, str]:
    levels = [level.partition("=") for level in (collection or "").split("/")[2:]]
    return {name: unquote(value) for name, _, value in levels}


def _scope(**ids: Any) -> dict[str, str]:
    scope = {}
    for name, value in ids.items():
        if value is None:
            continue
        value = str(value).strip()
        if not value:
            raise ValueError(f"Invalid {name}: cannot be empty or whitespace-only. Provide a valid identifier.")
        if any(character.isspace() for character in value):
            raise ValueError(f"Invalid {name}: cannot contain whitespace. Provide a valid identifier without spaces.")
        scope[name] = value
    return scope


def _messages(messages: Messages) -> list[dict[str, Any]]:
    if isinstance(messages, str):
        messages = [{"role": "user", "content": messages}]
    elif isinstance(messages, Mapping):
        messages = [messages]
    elif not isinstance(messages, list):
        raise ValueError("messages must be str, dict, or list[dict]")
    result = []
    for message in messages:
        role, content = message.get("role"), message.get("content")
        if role is None or role == "system" or content is None:
            continue
        if not isinstance(content, str):
            parts = content if isinstance(content, list) else [content]
            texts = [part["text"] for part in parts if isinstance(part, Mapping) and part.get("type") == "text"]
            if len(texts) < len(parts):
                raise UnsupportedError("a message has content that is not text, and only text can be stored")
            content = " ".join(texts)
        result.append({**message, "content": content})
    return result


def _own(metadata: Mapping[str, Any] | None) -> dict[str, Any]:
    """The metadata of the caller without the fields that have another meaning. mem0 overwrites these too."""
    metadata = metadata or {}
    ignored = sorted(_IDENTITY & metadata.keys())
    if ignored:
        warnings.warn(f"ignoring {ignored} in the metadata: ids are arguments of add()", stacklevel=2)
    return {key: value for key, value in metadata.items() if key not in _RESERVED}


def _expiration(value: str | date | None) -> str | None:
    if value is None:
        return None
    if isinstance(value, datetime):
        value = value.date()
    try:
        return (value if isinstance(value, date) else date.fromisoformat(value)).isoformat()
    except (TypeError, ValueError):
        raise ValueError("expiration_date must be a valid date in YYYY-MM-DD format.") from None


def _check_top_k(top_k: int) -> None:
    if not isinstance(top_k, int) or isinstance(top_k, bool):
        raise ValueError("top_k must be a valid integer")
    if top_k < 0:
        raise ValueError(f"Invalid top_k: {top_k}. Must be a non-negative integer.")


def _chosen(extractor: _Function | None, infer: bool | None) -> _Function | None:
    if infer and extractor is None:
        raise UnsupportedError(
            "infer=True needs a model, and memoryd calls none: pass an `extractor` to the constructor, "
            "or leave `infer` out to store the messages as they are"
        )
    return None if infer is False else extractor


def _refuse(**arguments: Any) -> None:
    for name, value in arguments.items():
        if value is not None:
            raise UnsupportedError(f"the argument `{name}` is not supported")


def _refuse_keywords(method: str, keywords: Mapping[str, Any]) -> None:
    ids = sorted(keywords.keys() & set(_SCOPES))
    if ids:
        raise ValueError(
            f"Top-level entity parameters {ids} are not supported in {method}(). "
            "Use filters={'user_id': '...'} instead."
        )
    if keywords:
        raise TypeError(f"{method}() got an unexpected keyword argument '{next(iter(keywords))}'")


def _config(config: Mapping[str, Any]) -> dict[str, Any]:
    unknown = sorted(config.keys() - {"path", "extractor", "embedder", "options"})
    # The setting of mem0 has the same name and is a mapping.
    if isinstance(config.get("embedder"), Mapping):
        unknown = sorted([*unknown, "embedder"])
    if unknown:
        raise UnsupportedError(
            f"the settings {unknown} are not supported, because memoryd has no model and no other database: "
            "pass `path`, and an `extractor` or an `embedder` to use a model"
        )
    return dict(config)


def _compile(filters: Mapping[str, Any]) -> _Condition:
    """The filters of mem0 as a function, so that a mistake in them is noticed before the search."""
    conditions = [_condition(key, value) for key, value in filters.items()]
    return lambda payload: all(condition(payload) for condition in conditions)


def _condition(key: str, value: Any) -> _Condition:
    if key in ("AND", "OR", "NOT"):
        if not isinstance(value, list) or not value:
            raise ValueError(f"{key} operator requires a non-empty list of conditions")
        parts = [_compile(part) for part in value]
        if key == "AND":
            return lambda payload: all(part(payload) for part in parts)
        if key == "OR":
            return lambda payload: any(part(payload) for part in parts)
        return lambda payload: not any(part(payload) for part in parts)
    if value == "*":
        return lambda payload: key in payload
    if isinstance(value, list):
        value = {"in": value}
    elif not isinstance(value, Mapping):
        value = {"eq": value}
    for operator, operand in value.items():
        if operator not in COMPARISONS:
            raise ValueError(f"Unsupported metadata filter operator: {operator}")
        if operator in ("in", "nin") and not isinstance(operand, list):
            raise ValueError(f"The operator {operator} for {key} requires a list")
    return lambda payload: (
        key in payload and all(COMPARISONS[operator](payload[key], operand) for operator, operand in value.items())
    )
