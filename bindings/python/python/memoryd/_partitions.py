"""Collections that can be found by label, for the interfaces of other libraries.

They ask for everything of a user, or for everything below a namespace, and that can be many collections, while memoryd
filters by the exact name of one. So every partition is entered under each of its labels, as a document without text.
"""

from __future__ import annotations

import sys
from collections.abc import Callable, Collection, Iterable, Sequence
from contextlib import suppress
from hashlib import sha256
from typing import Final
from urllib.parse import quote

from ._errors import NotFoundError
from ._native import Store
from ._types import Document, Filter, Hit, Query, SourceInfo

UNLIMITED: Final = sys.maxsize


def escape(text: str) -> str:
    """Percent-encodes like ``encodeURIComponent`` in JavaScript, so that both packages can use one store."""
    return quote(text, safe="!'()*")


class Partitions:
    """The partitions of one interface in a store.

    ``root`` starts the names of all its collections, so that nothing else in the store is ever touched. A partition has
    one collection for each of ``kinds``.
    """

    def __init__(self, store: Store, root: str, kinds: Sequence[str] = ("items",)) -> None:
        self._store = store
        self._root = root
        self._kinds = kinds

    def collection(self, partition: str, kind: str = "items") -> str:
        """The name of a collection of a partition."""
        return f"{self._root}/{kind}/{partition}"

    def entries(self, partition: str, labels: Iterable[str]) -> list[Document]:
        """What makes a partition known. Belongs into the transaction that stores its first item."""
        return [
            Document(self._entry_id(label, partition), "", collection=self._label(label), meta=partition)
            for label in labels
        ]

    def labelled(self, label: str) -> set[str]:
        """The partitions entered under a label."""
        entries = self._store.sources(Filter(collections=[self._label(label)]), UNLIMITED)
        return {entry.meta for entry in entries}

    def forget_if_empty(self, partition: str, labels: Sequence[str]) -> None:
        """Removes the entries of a partition that has nothing left."""
        if self._in_use(partition):
            return
        entries = self.entries(partition, labels)
        for entry in entries:
            self.delete(entry.id)
        # Another process can have stored an item since the first look.
        if self._in_use(partition):
            self._store.put_documents(entries)

    def sources(
        self,
        partitions: Collection[str],
        *,
        kinds: Sequence[str] = ("items",),
        accept: Callable[[SourceInfo], bool] = lambda _: True,
        limit: int = UNLIMITED,
    ) -> list[SourceInfo]:
        """The accepted ones of the first ``limit`` sources in these partitions, most recently updated first."""
        collections = [self.collection(partition, kind) for partition in partitions for kind in kinds]
        # A filter without collections would let everything through.
        if not collections:
            return []
        return [info for info in self._store.sources(Filter(collections=collections), limit) if accept(info)]

    def search(
        self,
        text: str,
        partitions: Collection[str],
        *,
        limit: int,
        accept: Callable[[SourceInfo], bool] = lambda _: True,
        min_evidence: float | None = None,
    ) -> list[tuple[Hit, SourceInfo]]:
        """The best accepted items in these partitions, one hit for each."""
        if not partitions:
            return []

        def run(exclude: Sequence[str]) -> tuple[list[tuple[Hit, SourceInfo]], bool]:
            hits = self._store.search(
                Query(
                    text,
                    budget=UNLIMITED,
                    limit=limit,
                    per_source=1,
                    min_evidence=min_evidence,
                    filter=Filter(
                        kinds=["document"],
                        collections=[self.collection(partition) for partition in partitions],
                        exclude_sources=exclude,
                    ),
                )
            )
            found = []
            for hit in hits:
                # Deleted since the search.
                with suppress(NotFoundError):
                    info = self._store.source(hit.source or "")
                    if accept(info):
                        found.append((hit, info))
            return found, len(found) == len(hits)

        found, complete = run([])
        if not complete:
            # What was refused has displaced something else. Leaving it out beforehand means reading all metadata.
            refused = self.sources(partitions, accept=lambda info: not accept(info))
            found, _ = run([info.id for info in refused])
        return found

    def delete(self, id: str) -> bool:
        """Deletes a source, and says whether it was still there."""
        try:
            self._store.delete_source(id)
        except NotFoundError:
            return False
        return True

    def clear(self) -> None:
        """Deletes everything in all partitions."""
        for info in self._store.sources(Filter(), UNLIMITED):
            if info.collection is not None and info.collection.startswith(f"{self._root}/"):
                self.delete(info.id)

    def _label(self, label: str) -> str:
        return f"{self._root}/labels/{label}"

    def _entry_id(self, label: str, partition: str) -> str:
        # Both names together could be longer than an id may be.
        return f"{self._root}/labels/{sha256(f'{label}:{partition}'.encode()).hexdigest()}"

    def _in_use(self, partition: str) -> bool:
        return bool(self.sources([partition], kinds=self._kinds, limit=1))
