"""Turns with a key, conversations that are replaced, metadata on hits, and the search while somebody types."""

from __future__ import annotations

from datetime import datetime, timedelta, timezone

import pytest

from memoryd import (
    Conversation,
    Document,
    Filter,
    InvalidInputError,
    NotFoundError,
    Query,
    Store,
    Turn,
    TurnItem,
)

MARCH = datetime(2026, 3, 2, 9, tzinfo=timezone.utc)


def test_a_turn_is_recognised_by_its_key(store: Store) -> None:
    store.put_turns("chat", [Turn("user", "Tuesday works.", key="a"), Turn("user", "Bring the maps.")])
    stored = store.put_turns("chat", [Turn("user", "Friday works.", key="a")])
    assert (stored.changed, stored.added, stored.references) == (1, 0, ["turn:chat#0"])
    turn = store.turn("chat", "a")
    assert (turn.reference, turn.text, turn.key) == ("turn:chat#0", "Friday works.", "a")
    assert [turn.key for turn in store.turns("chat")] == ["a", None]
    item = store.open_item("turn:chat#0")
    assert isinstance(item, TurnItem) and item.turn == turn
    assert [hit.key for hit in store.search("friday maps")] == ["a", None]
    assert store.search("tuesday") == []

    with pytest.raises(NotFoundError) as raised:
        store.turn("chat", "b")
    error = raised.value
    assert (error.kind, error.conversation, error.key, error.id) == ("key", "chat", "b", None)
    with pytest.raises(NotFoundError) as raised:
        store.turn("nothing", "a")
    assert (raised.value.kind, raised.value.id) == ("source", "nothing")
    with pytest.raises(InvalidInputError) as invalid:
        store.put_turns("chat", [Turn("user", "x", key="k"), Turn("user", "y", key="k")])
    assert invalid.value.field == "turn.key"


def test_a_conversation_is_replaced(store: Store) -> None:
    turns = [Turn("user", "Tuesday works.", key="a"), Turn("user", "Bring the maps.", key="b")]
    assert store.replace_turns(Conversation("chat", title="Trip"), turns).created
    edited = store.replace_turns("chat", iter([Turn("user", "Friday works.", key="a")]))
    assert (edited.changed, edited.removed, edited.added, edited.unchanged) == (1, 1, 0, 0)
    assert [turn.text for turn in store.turns("chat")] == ["Friday works."]
    assert store.replace_turns("chat", []).removed == 1
    assert store.turns("chat") == []


def test_hits_have_metadata_on_request(store: Store) -> None:
    store.put_document(Document("a", "The kiln is hot.", metadata={"n": 1}))
    store.put_turns(Conversation("chat", metadata=["x"]), [Turn("user", "Is the kiln hot?", metadata={"call": "c1"})])

    def found(query: Query) -> dict[str | None, tuple[object, object]]:
        return {hit.source: (hit.source_metadata, hit.turn_metadata) for hit in store.search(query)}

    assert found(Query("kiln")) == {"a": (None, None), "chat": (None, None)}
    assert found(Query("kiln", metadata=True)) == {"a": ({"n": 1}, None), "chat": (["x"], {"call": "c1"})}
    hits = store.search(Query("kiln", metadata=True).for_context())
    assert store.render(hits).hits == hits


def test_recent_sources_of_some_collections_come_first(store: Store) -> None:
    store.put_documents(
        Document(name, "Text.", collection=collection, time=MARCH + timedelta(days=day))
        for day, (name, collection) in enumerate([("old", "mira/plans"), ("middle", "olin"), ("new", "olin")])
    )

    def recent(*collections: str) -> list[str | None]:
        return [hit.source for hit in store.search(Query("kiln", recent=2, recent_collections=collections))]

    assert recent() == ["new", "middle"]
    assert recent("mira") == ["old", "new"]


def test_a_search_while_somebody_types_needs_its_index(store: Store) -> None:
    store.put_document(Document("a", "We are happier with the renovated kitchen.", title="Home"))
    store.put_turns("chat", [Turn("user", "Is the kitchen done?", author="Tomasz")])
    typed = Query("renov kitch", mode="typeahead")
    with pytest.raises(InvalidInputError) as raised:
        store.search(typed)
    assert raised.value.field == "query.mode"
    assert not store.stats().typeahead

    store.set_typeahead(True)
    assert store.stats().typeahead
    assert [hit.reference for hit in store.search(typed)] == ["doc:a#0"]
    assert [hit.reference for hit in store.search(Query("toma k", mode="typeahead"))] == ["turn:chat#0"]
    turns = Filter(kinds=["turn"])
    assert len(store.search(Query("kitch", mode="typeahead", filter=turns))) == 1

    store.set_typeahead(False)
    with pytest.raises(InvalidInputError):
        store.search(typed)
