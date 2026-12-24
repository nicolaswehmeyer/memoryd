from __future__ import annotations

from collections.abc import Iterable
from contextlib import suppress
from typing import Any, NamedTuple

from .._errors import NotFoundError
from .._native import Store
from .._types import Conversation, Turn


class Entry(NamedTuple):
    """A message of an agent framework, and what of it is searched."""

    value: Any
    """The message as JSON. It has more to it than a turn, for example tool calls, and has to come back unchanged."""
    role: str
    text: str
    author: str | None = None


class Log:
    """The messages of a session as the turns of a conversation, with the whole message as metadata.

    The conversation and its collection have the same name.
    """

    def __init__(self, store: Store, id: str) -> None:
        self.id = id
        self._store = store

    def add(self, entries: Iterable[Entry]) -> None:
        """Adds messages, all or none."""
        # Without a time, equal messages stay two.
        turns = [Turn(entry.role, entry.text, author=entry.author, metadata=entry.value) for entry in entries]
        if turns:
            self._store.put_turns(Conversation(self.id, collection=self.id), turns)

    def values(self) -> list[Any]:
        """All messages, oldest first."""
        try:
            return [turn.metadata for turn in self._store.turns(self.id)]
        except NotFoundError:
            return []

    def pop(self) -> Any | None:
        """Removes the last message and returns it, or ``None`` if there is none."""
        while True:
            try:
                turns = self._store.turns(self.id)
            except NotFoundError:
                return None
            if not turns:
                return None
            # Not found means that somebody else has taken it since.
            with suppress(NotFoundError):
                self._store.delete_turn(turns[-1].reference)
                return turns[-1].metadata

    def clear(self) -> None:
        """Deletes all messages."""
        with suppress(NotFoundError):
            self._store.delete_source(self.id)
