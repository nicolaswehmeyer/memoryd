"""What the interfaces of other libraries share: each keeps its items as documents in collections of its own."""

from __future__ import annotations

import sys
from collections.abc import Callable
from dataclasses import replace
from itertools import islice
from typing import Final
from urllib.parse import quote

from ._errors import NotFoundError
from ._native import Store
from ._types import Filter, Hit, Query

UNLIMITED: Final = sys.maxsize


def escape(text: str) -> str:
    """Percent-encodes like ``encodeURIComponent`` in JavaScript, so that both packages can use one store.

    The result has no slash, so it can be one level of a collection.
    """
    return quote(text, safe="!'()*")


def delete(store: Store, id: str) -> bool:
    """Deletes a source, and says whether it was still there."""
    try:
        store.delete_source(id)
    except NotFoundError:
        return False
    return True


def search(store: Store, query: Query, limit: int, accept: Callable[[Hit], bool]) -> list[Hit]:
    """The best accepted documents, one hit for each. ``accept`` has the conditions that a filter cannot express.

    The hits have the metadata of their documents.
    """
    query = replace(query, budget=None, per_source=1, metadata=True, filter=replace(query.filter, kinds=["document"]))
    found: list[Hit] = []
    # What was refused, and several passages of one document, can displace something else, so a search that comes back
    # with too little looks as far as it can.
    for reach in (min(limit, Query.MAX_LIMIT), Query.MAX_LIMIT):
        hits = store.search(replace(query, limit=reach))
        found = list(islice(filter(accept, hits), limit))
        if len(found) == limit or not hits:
            break
    return found


def clear(store: Store, collection: str) -> None:
    """Deletes everything in a collection and below it."""
    for info in store.sources(Filter(collection_prefixes=[collection]), UNLIMITED):
        delete(store, info.id)
