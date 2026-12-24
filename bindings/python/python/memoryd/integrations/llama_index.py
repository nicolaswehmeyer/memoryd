"""A LlamaIndex retriever on top of a memoryd store.

Needs ``pip install memoryd[llama-index]``.
"""

from __future__ import annotations

import asyncio
from collections.abc import Callable

from llama_index.core.callbacks import CallbackManager
from llama_index.core.retrievers import BaseRetriever
from llama_index.core.schema import NodeWithScore, QueryBundle, TextNode

from .._native import Store
from .._types import Query
from ._hits import metadata, score

__all__ = ["MemorydRetriever"]


class MemorydRetriever(BaseRetriever):
    """Finds documents, turns and facts of a store, which the caller closes.

    ``to_query`` makes the query from the text asked for, to set a limit, a budget, a filter or a vector:
    ``to_query=lambda text: Query(text, limit=5)``.

    A node has the reference of the hit as its id. Its score is the share of the query's words it has, from 0 to 1,
    or the similarity of its vector if that is higher, and ``None`` for a hit that has neither. The nodes come in the order of memoryd, which depends on more than that.
    """

    def __init__(
        self,
        store: Store,
        *,
        to_query: Callable[[str], Query] = Query,
        callback_manager: CallbackManager | None = None,
    ) -> None:
        super().__init__(callback_manager=callback_manager)
        self._store = store
        self._to_query = to_query

    def _retrieve(self, query_bundle: QueryBundle) -> list[NodeWithScore]:
        return [
            NodeWithScore(
                node=TextNode(id_=hit.reference, text=hit.text, metadata=metadata(hit)), score=score(hit)
            )
            for hit in self._store.search(self._to_query(query_bundle.query_str))
        ]

    async def _aretrieve(self, query_bundle: QueryBundle) -> list[NodeWithScore]:
        return await asyncio.to_thread(self._retrieve, query_bundle)
