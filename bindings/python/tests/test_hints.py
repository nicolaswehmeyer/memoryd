from __future__ import annotations

import io
from array import array
from dataclasses import astuple, replace
from pathlib import Path
from typing import Any

import pytest

from memoryd import (
    ColumnWeights,
    Conversation,
    Document,
    Filter,
    Hint,
    InvalidInputError,
    ItemOrigin,
    NotFoundError,
    Options,
    PassageVector,
    PendingHint,
    Query,
    SourceOrigin,
    Store,
    Tuning,
    Turn,
)

SECRET = "Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789"


def filled(store: Store) -> None:
    store.put_document(Document("trip", "# Plan\n\nWe take the 7:40 from platform 3.", title="Outing"))
    store.put_turns(
        Conversation("chat", title="Lunch"), [Turn("user", "The blue one, please.", author="Mira", key="m1")]
    )
    store.put_hints(
        [
            Hint(ItemOrigin("doc:trip#0"), "zeppelin departure"),
            Hint(SourceOrigin("chat"), "zeppelin colours"),
            Hint(ItemOrigin("turn:chat#0"), "zeppelin varnish"),
        ]
    )


def test_hints_find_an_item_and_are_in_nothing_that_is_returned(path: Path) -> None:
    with Store.open(path, Options(embed_hints=True)) as store:
        filled(store)
        store.set_typeahead(True)
        query = Query("zeppelin", metadata=True, recent=2)
        hits = store.search(query)
        assert {hit.reference for hit in hits} == {"doc:trip#0", "turn:chat#0"}
        assert all(hit.scores.evidence == 1 for hit in hits)
        returned: list[Any] = [
            hits,
            store.search_reranked(query, lambda _, passages: [len(passage) for passage in passages], 5),
            store.context(query),
            store.render(hits),
            store.open_item("doc:trip#0"),
            store.open_item("turn:chat#0"),
            store.document("trip"),
            store.turns("chat"),
            store.turn("chat", "m1"),
            store.source("chat"),
            store.sources(Filter(), 10),
            store.pending_hints(Filter(), 10),
            store.stats(),
        ]
        assert "zeppelin" not in repr(returned)
        assert store.search(Query("zepp", mode="typeahead")) == []
        # Only who asks for them gets them.
        assert store.hint(SourceOrigin("chat")) == "zeppelin colours"
        assert [pending.hints for pending in store.pending_vectors(10)] == [
            "zeppelin departure",
            "zeppelin colours\nzeppelin varnish",
        ]


def test_the_items_without_hints_are_listed(store: Store) -> None:
    store.put_document(Document("trip", "# Plan\n\nWe take the 7:40.", title="Outing", collection="travel"))
    store.put_turns("chat", [Turn("user", "The blue one.", author="Mira")])
    [passage, turn] = store.pending_hints(Filter(), 10)
    assert passage == PendingHint(
        reference="doc:trip#0", title="Outing", heading="Plan", role=None, author=None, text=passage.text
    )
    assert (turn.reference, turn.role, turn.author, turn.text) == ("turn:chat#0", "user", "Mira", "The blue one.")
    assert store.pending_hints(Filter(), 1) == [passage]
    assert store.pending_hints(Filter(collections=["travel"]), 10) == [passage]
    # An empty text says that there is nothing to add.
    assert store.put_hints(Hint(ItemOrigin(item.reference), "") for item in [passage, turn]) == 2
    assert store.pending_hints(Filter(), 10) == []
    assert store.stats().hints == 2


def test_hints_are_replaced_redacted_and_deleted(store: Store) -> None:
    filled(store)
    target = ItemOrigin("doc:trip#0")
    assert store.put_hints([Hint(target, "zeppelin departure")]) == 0
    assert store.put_hints([Hint(target, f"harbour {SECRET}")]) == 1
    assert "abcdefghijkl" not in (store.hint(target) or "")
    assert store.delete_hints([target, target]).hints == 1
    assert store.hint(target) is None
    assert store.search("harbour") == []
    assert store.delete_source("chat").hints == 2


def test_the_target_of_a_hint_is_checked(store: Store) -> None:
    filled(store)
    with pytest.raises(InvalidInputError) as raised:
        store.put_hints([Hint(ItemOrigin("entity:mira"), "x")])
    assert raised.value.field == "hint.target"
    with pytest.raises(NotFoundError):
        store.put_hints([Hint(ItemOrigin("doc:trip#0"), "new"), Hint(SourceOrigin("gone"), "x")])
    assert store.hint(ItemOrigin("doc:trip#0")) == "zeppelin departure", "all or none"
    wrong: Any = "trip"
    with pytest.raises(TypeError, match="hint.target: expected ItemOrigin or SourceOrigin, got str"):
        store.put_hints([Hint(wrong, "x")])
    with pytest.raises(TypeError):
        store.hint(wrong)


def test_the_weight_of_hints_can_be_set(path: Path) -> None:
    def order(weight: float) -> list[str | None]:
        with Store.open(path, Options(tuning=Tuning(columns=ColumnWeights(hints=weight)))) as store:
            return [hit.source for hit in store.search("heron")]

    with Store.open(path) as store:
        store.put_documents([Document("said", "A heron at the lake."), Document("hinted", "A bird at the lake.")])
        store.put_hints([Hint(ItemOrigin("doc:hinted#0"), "heron")])
    assert order(0.1) == ["said", "hinted"]
    assert order(20) == ["hinted", "said"]


def test_an_export_with_hints_and_keys_comes_back_equal(store: Store, tmp_path: Path) -> None:
    filled(store)
    store.put_vectors("m", [PassageVector("doc:trip#0", array("f", [1, 0]))])
    store.set_typeahead(True)
    exported = io.BytesIO()
    store.export(exported)
    exported.seek(0)
    with Store.import_(tmp_path / "copy.db", exported) as copy:
        for target in (ItemOrigin("doc:trip#0"), SourceOrigin("chat"), ItemOrigin("turn:chat#0")):
            assert copy.hint(target) == store.hint(target) is not None
        assert copy.turn("chat", "m1") == store.turn("chat", "m1")
        assert copy.turns("chat") == store.turns("chat")
        assert copy.document("trip") == store.document("trip")
        assert replace(copy.stats(), file_bytes=0) == replace(store.stats(), file_bytes=0)
        again = io.BytesIO()
        copy.export(again)
        assert again.getvalue().splitlines()[1:] == exported.getvalue().splitlines()[1:]
        query = Query("zeppelin", metadata=True)
        assert [astuple(hit) for hit in copy.search(query)] == [astuple(hit) for hit in store.search(query)]
