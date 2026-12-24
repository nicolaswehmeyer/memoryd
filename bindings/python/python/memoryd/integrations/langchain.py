"""A LangChain retriever and a chat message history on top of a memoryd store.

Needs ``pip install memoryd[langchain]``.
"""

from __future__ import annotations

from collections.abc import Callable, Sequence

from langchain_core.callbacks import CallbackManagerForRetrieverRun
from langchain_core.chat_history import BaseChatMessageHistory
from langchain_core.documents import Document
from langchain_core.messages import BaseMessage, message_to_dict, messages_from_dict
from langchain_core.retrievers import BaseRetriever

from .._native import Store
from .._types import Query
from ._hits import metadata
from ._log import Entry, Log

__all__ = ["MemorydChatMessageHistory", "MemorydRetriever"]

_ROLES = {"human": "user", "ai": "assistant"}


class MemorydRetriever(BaseRetriever):
    """Finds documents, turns and facts of a store, which the caller closes.

    A result has the reference of the hit as ``id``, and in its metadata where it comes from and its scores.
    """

    store: Store
    """The store to search."""
    to_query: Callable[[str], Query] = Query
    """Makes the query from the text asked for, to set a limit, a budget, a filter or a vector:
    ``to_query=lambda text: Query(text, limit=5)``."""

    def _get_relevant_documents(self, query: str, *, run_manager: CallbackManagerForRetrieverRun) -> list[Document]:
        return [
            Document(id=hit.reference, page_content=hit.text, metadata=metadata(hit))
            for hit in self.store.search(self.to_query(query))
        ]


class MemorydChatMessageHistory(BaseChatMessageHistory):
    """The messages of one session, in a store that the caller closes.

    Every message is a turn of a conversation in :attr:`collection`, so a search of the store finds its text. Messages
    come back as they were, with tool calls and metadata, except for secrets that the redaction of the store has replaced.

    LangChain has deprecated its base class since langchain-core 1.6.4, in favour of the checkpointers of LangGraph.
    """

    def __init__(self, session_id: str, store: Store) -> None:
        super().__init__()
        self.session_id = session_id
        self._log = Log(store, f"langchain/{session_id}")

    @property
    def collection(self) -> str:
        """The collection of the store that has the messages."""
        return self._log.id

    @property
    def messages(self) -> list[BaseMessage]:  # type: ignore[override]
        """All messages, oldest first."""
        return messages_from_dict(self._log.values())

    def add_messages(self, messages: Sequence[BaseMessage]) -> None:
        """Adds messages, all or none."""
        self._log.add(
            Entry(message_to_dict(message), _ROLES.get(message.type, message.type), message.text, message.name)
            for message in messages
        )

    def clear(self) -> None:
        """Deletes all messages of the session."""
        self._log.clear()
