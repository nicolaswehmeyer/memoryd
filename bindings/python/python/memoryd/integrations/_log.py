from __future__ import annotations

import threading
import time
import uuid
from collections.abc import Iterable
from contextlib import suppress
from typing import Any

from .._errors import NotFoundError
from .._native import Store
from .._partitions import UNLIMITED
from .._types import Document, Filter, SourceInfo

_clock = threading.Lock()
_last = 0


def _now(count: int) -> range:
    """``count`` nanoseconds that no other call in this process gets, later than all before."""
    global _last
    with _clock:
        first = max(time.time_ns(), _last + 1)
        _last = first + count - 1
        return range(first, first + count)


class Log:
    """JSON values in the order they were added, one document for each in a collection of their own.

    Turns of a conversation hold a role and a text only, and cannot be deleted one by one. The messages of agent
    frameworks have more to them, for example tool calls, and have to come back unchanged.
    """

    def __init__(self, store: Store, collection: str) -> None:
        self.collection = collection
        self._store = store

    def add(self, entries: Iterable[tuple[str, Any]]) -> None:
        """Adds values, each with the text it is found by."""
        entries = list(entries)
        # The ids sort by time. Processes that add in the same moment are kept apart by the random part.
        documents = [
            Document(f"{self.collection}/{moment:020}-{uuid.uuid4().hex}", text, collection=self.collection, meta=value)
            for moment, (text, value) in zip(_now(len(entries)), entries, strict=True)
        ]
        self._store.put_documents(documents)

    def values(self) -> list[Any]:
        """All values, oldest first."""
        return [source.meta for source in self._sources()]

    def pop(self) -> Any | None:
        """Removes the last value and returns it, or ``None`` if there is none."""
        for source in reversed(self._sources()):
            try:
                self._store.delete_source(source.id)
            except NotFoundError:
                # Somebody else has taken it since.
                continue
            return source.meta
        return None

    def clear(self) -> None:
        """Deletes all values."""
        for source in self._sources():
            with suppress(NotFoundError):
                self._store.delete_source(source.id)

    def _sources(self) -> list[SourceInfo]:
        sources = self._store.sources(Filter(collections=[self.collection]), UNLIMITED)
        return sorted(sources, key=lambda source: source.id)
