"""A LangGraph store in a memoryd file, for long-term memory that is shared between threads.

Needs ``pip install memoryd[langgraph]``.
"""

from __future__ import annotations

import asyncio
from collections.abc import Callable, Iterable, Mapping, Sequence
from contextlib import suppress
from typing import Any, Final
from urllib.parse import unquote

from langgraph.store.base import (
    BaseStore,
    GetOp,
    Item,
    ListNamespacesOp,
    MatchCondition,
    Op,
    PutOp,
    Result,
    SearchItem,
    SearchOp,
    get_text_at_path,
)

from .._conditions import COMPARISONS
from .._documents import UNLIMITED, delete, escape, search
from .._errors import NotFoundError
from .._native import Store
from .._types import Document, Filter, Hit, Query, SourceInfo
from ._hits import score

__all__ = ["MemorydStore"]

_ROOT: Final = "langgraph"
_OPERATORS: Final = ("eq", "ne", "gt", "gte", "lt", "lte")

_Namespace = tuple[str, ...]


class MemorydStore(BaseStore):
    """A :class:`langgraph.store.base.BaseStore` on top of an open store, which the caller closes.

    An item is a document: its value is the metadata, and the text to search is taken from ``fields``, paths as in the
    ``fields`` of LangGraph's ``IndexConfig``. ``"$"`` stands for all texts and numbers in the value. No embedding model
    is needed, and a search with a query returns only items that share words with it, with the share as ``score``.

    Items do not expire: a ``ttl`` raises ``NotImplementedError``.
    """

    __slots__ = ("_fields", "_store")

    def __init__(self, store: Store, *, fields: Sequence[str] = ("$",)) -> None:
        self._store = store
        self._fields = fields

    def batch(self, ops: Iterable[Op]) -> list[Result]:
        """Runs operations. The reads see the store as it was before the writes, which are stored together."""
        ops = list(ops)
        results = [self._read(op) for op in ops]
        # The last write to a key counts.
        writes = {(op.namespace, op.key): op for op in ops if isinstance(op, PutOp)}
        self._put([op for op in writes.values() if op.value is not None])
        for op in writes.values():
            if op.value is None:
                delete(self._store, _id(op.namespace, op.key))
        return results

    async def abatch(self, ops: Iterable[Op]) -> list[Result]:
        """Like :meth:`batch`, in a thread."""
        return await asyncio.to_thread(self.batch, ops)

    def _read(self, op: Op) -> Result:
        if isinstance(op, GetOp):
            return self._get(op)
        if isinstance(op, SearchOp):
            return self._search(op)
        if isinstance(op, ListNamespacesOp):
            return self._list_namespaces(op)
        if isinstance(op, PutOp):
            return None
        raise ValueError(f"Unknown operation type: {type(op)}")

    def _put(self, ops: Sequence[PutOp]) -> None:
        documents = []
        for op in ops:
            fields = self._fields if op.index is None else op.index or ()
            value = dict(op.value or {})
            documents.append(
                Document(
                    _id(op.namespace, op.key),
                    "\n\n".join(text for field in fields for text in _texts(value, field)),
                    collection=_collection(op.namespace),
                    metadata={"namespace": list(op.namespace), "key": op.key, "value": value},
                )
            )
        self._store.put_documents(documents)

    def _get(self, op: GetOp) -> Item | None:
        try:
            return Item(**_fields_of(self._store.source(_id(op.namespace, op.key))))
        except NotFoundError:
            return None

    def _search(self, op: SearchOp) -> list[SearchItem]:
        below = Filter(collection_prefixes=[_collection(op.namespace_prefix)])
        end = op.offset + op.limit
        matches = _condition(op.filter or {})
        if op.query:
            hits = search(
                self._store, Query(op.query, filter=below), end, lambda hit: matches(hit.source_metadata["value"])
            )
            return self._found(hits[op.offset :])
        sources = [source for source in self._store.sources(below, UNLIMITED) if matches(source.metadata["value"])]
        return [SearchItem(**_fields_of(source)) for source in sources[op.offset : end]]

    def _found(self, hits: Iterable[Hit]) -> list[SearchItem]:
        items = []
        for hit in hits:
            # A hit does not say when its document was created. Not found means that it was deleted since the search.
            with suppress(NotFoundError):
                items.append(SearchItem(**_fields_of(self._store.source(hit.source or "")), score=score(hit)))
        return items

    def _list_namespaces(self, op: ListNamespacesOp) -> list[_Namespace]:
        collections = self._store.collections(Filter(collection_prefixes=[_ROOT]))
        namespaces = [tuple(map(unquote, collection.name.split("/")[1:])) for collection in collections]
        matching = {
            namespace[: op.max_depth]
            for namespace in namespaces
            if all(_matches(namespace, condition) for condition in op.match_conditions or ())
        }
        return sorted(matching)[op.offset : op.offset + op.limit]


def _collection(namespace: _Namespace) -> str:
    return "/".join([_ROOT, *map(escape, namespace)])


def _id(namespace: _Namespace, key: str) -> str:
    # An escaped namespace has no colon, so the first one ends it.
    return f"{_collection(namespace)}:{key}"


def _fields_of(source: SourceInfo) -> dict[str, Any]:
    return {
        "namespace": tuple(source.metadata["namespace"]),
        "key": source.metadata["key"],
        "value": source.metadata["value"],
        "created_at": source.created,
        "updated_at": source.updated,
    }


def _texts(value: Any, path: str) -> list[str]:
    if path != "$":
        return get_text_at_path(value, path)
    # LangGraph takes the whole value as JSON here. The names of the fields would be words to search.
    if isinstance(value, Mapping):
        value = list(value.values())
    if isinstance(value, (list, tuple)):
        return [text for item in value for text in _texts(item, path)]
    return [] if value is None or isinstance(value, bool) else [str(value)]


def _matches(namespace: _Namespace, condition: MatchCondition) -> bool:
    path = tuple(condition.path)
    if len(namespace) < len(path):
        return False
    part = namespace[: len(path)] if condition.match_type == "prefix" else namespace[len(namespace) - len(path) :]
    return all(expected in ("*", label) for label, expected in zip(part, path, strict=True))


def _condition(expected: Any) -> Callable[[Any], bool]:
    """A filter as a function: operators such as ``$gt``, a mapping of fields, or a value to be equal to."""
    if not isinstance(expected, Mapping):
        return lambda value: bool(value == expected)
    if not any(name.startswith("$") for name in expected):
        fields = {name: _condition(part) for name, part in expected.items()}
        return lambda value: (
            isinstance(value, Mapping) and all(matches(value.get(name)) for name, matches in fields.items())
        )
    for name in expected:
        if name.removeprefix("$") not in _OPERATORS or not name.startswith("$"):
            raise ValueError(f"Unsupported operator: {name}")
    comparisons = [(COMPARISONS[name[1:]], operand) for name, operand in expected.items()]
    return lambda value: all(compare(value, operand) for compare, operand in comparisons)
