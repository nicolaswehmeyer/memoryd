"""A session of the OpenAI Agents SDK in a memoryd store.

Needs ``pip install memoryd[openai-agents]``.
"""

from __future__ import annotations

import asyncio
from typing import Any, cast

from agents import TResponseInputItem
from agents.memory import SessionSettings, await_session_mutation, resolve_session_limit

from .._native import Store
from ._log import Entry, Log

__all__ = ["MemorydSession"]


class MemorydSession:
    """The conversation history of one session, in a store that the caller closes. Implements ``agents.Session``.

    Every item is a turn of a conversation in :attr:`collection`, so a search of the store finds the text of the
    messages. Items come back as they were, except for secrets that the redaction of the store has replaced. Open the
    store with ``Options(redaction="off")`` if the model has to see them again.
    """

    def __init__(self, session_id: str, store: Store, session_settings: SessionSettings | None = None) -> None:
        self.session_id = session_id
        self.session_settings = session_settings
        self._log = Log(store, f"openai-agents/{session_id}")

    @property
    def collection(self) -> str:
        """The collection of the store that has the items."""
        return self._log.id

    async def get_items(self, limit: int | None = None) -> list[TResponseInputItem]:
        """The last ``limit`` items, oldest first. All without a limit here and in the settings."""
        limit = resolve_session_limit(limit, self.session_settings)
        items = await asyncio.to_thread(self._log.values)
        if limit is None:
            return items
        return items[-limit:] if limit > 0 else []

    async def add_items(self, items: list[TResponseInputItem]) -> None:
        """Adds items, all or none."""
        entries = [_entry(cast(dict[str, Any], item)) for item in items]
        await await_session_mutation(asyncio.to_thread(self._log.add, entries))

    async def pop_item(self) -> TResponseInputItem | None:
        """Removes the last item and returns it."""
        item = await await_session_mutation(asyncio.to_thread(self._log.pop))
        return cast("TResponseInputItem | None", item)

    async def clear_session(self) -> None:
        """Deletes all items of the session."""
        await await_session_mutation(asyncio.to_thread(self._log.clear))


def _entry(item: dict[str, Any]) -> Entry:
    # What has no role is named after its type, such as `function_call`.
    return Entry(item, str(item.get("role") or item.get("type") or "item"), _text(item))


def _text(item: dict[str, Any]) -> str:
    """The text of a message. Tool calls, their results and reasoning are kept, and not searched."""
    content = item.get("content")
    if isinstance(content, str):
        return content
    if item.get("type", "message") != "message" or not isinstance(content, list):
        return ""
    return "\n".join(part["text"] for part in content if isinstance(part.get("text"), str))
