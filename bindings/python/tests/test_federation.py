from __future__ import annotations

import threading
from array import array
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import pytest

from memoryd import (
    ClosedError,
    CloseInCallError,
    Conversation,
    Document,
    Federation,
    Hint,
    InvalidInputError,
    ItemOrigin,
    ModelMismatchError,
    Options,
    PassageVector,
    Query,
    Rendering,
    Statistics,
    Store,
    Turn,
)


@pytest.fixture
def shared(tmp_path: Path) -> Iterator[Store]:
    with Store.open(tmp_path / "shared.db") as store:
        store.put_turns(
            Conversation("standup", metadata={"team": 1}), [Turn("user", "The harbour fair is on Saturday.")]
        )
        yield store


@pytest.fixture
def private(tmp_path: Path) -> Iterator[Store]:
    with Store.open(tmp_path / "private.db") as store:
        store.put_turns("standup", [Turn("user", "I skip the harbour fair, too loud.", author="Tess", key="t1")])
        yield store


def test_every_hit_says_which_store_it_is_from(shared: Store, private: Store) -> None:
    stores = Federation({"shared": shared, "private": private})
    hits = stores.search(Query("harbour fair", metadata=True))
    # The same conversation id in both.
    assert [(hit.store, hit.reference) for hit in hits] == [("shared", "turn:standup#0"), ("private", "turn:standup#0")]
    assert [(hit.source_metadata, hit.key) for hit in hits] == [({"team": 1}, None), (None, "t1")]
    assert len(stores.search(Query("harbour fair", limit=1))) == 1
    assert [hit.store for hit in Federation({"b": private, "a": shared}).search("loud")] == ["b"]
    assert shared.search("harbour")[0].store is None

    context = stores.context("harbour fair")
    assert "(shared)" in context.text and "(private)" in context.text
    hits = stores.search(Query("harbour fair").for_context())
    assert stores.render(hits) == context
    assert "turn:standup#0" in stores.render(hits, Rendering(references=True)).text


def test_a_reranker_orders_the_passages_of_all_stores(shared: Store, private: Store) -> None:
    seen: list[list[str]] = []

    def longest(_: str, passages: list[str]) -> list[int]:
        seen.append(passages)
        return [len(passage) for passage in passages]

    hits = Federation({"shared": shared, "private": private}).search_reranked("harbour fair", longest, 5)
    assert [hit.store for hit in hits] == ["private", "shared"]
    assert len(seen) == 1 and len(seen[0]) == 2


def test_hints_find_what_they_belong_to_and_stay_out_of_the_result(shared: Store, private: Store) -> None:
    private.put_hints([Hint(ItemOrigin("turn:standup#0"), "zeppelin")])
    stores = Federation({"shared": shared, "private": private})
    [hit] = stores.search(Query("zeppelin", metadata=True))
    assert hit.store == "private"
    assert "zeppelin" not in repr([hit, stores.context("zeppelin")])


def test_the_statistics_decide_whether_one_store_changes_the_ranking_of_another(tmp_path: Path) -> None:
    with Store.open(tmp_path / "a.db") as few, Store.open(tmp_path / "b.db") as many:
        few.put_documents([Document("kiln", "The kiln is hot."), Document("glaze", "The glaze is dry.")])
        many.put_documents(Document(f"n{number}", f"Kiln number {number}.") for number in range(60))

        def evidence(statistics: Statistics) -> float | None:
            stores = Federation({"few": few, "many": many}, statistics=statistics)
            hits = stores.search(Query("kiln glaze", budget=None, limit=100))
            [found] = [hit for hit in hits if hit.source == "glaze"]
            return found.scores.evidence

        [alone] = [hit for hit in few.search("kiln glaze") if hit.source == "glaze"]
        assert evidence("separate") == alone.scores.evidence
        assert evidence("shared") != alone.scores.evidence


def test_what_does_not_fit_together_is_refused(shared: Store, private: Store, tmp_path: Path) -> None:
    with pytest.raises(InvalidInputError) as raised:
        Federation({"a": shared, "b": shared}).search("harbour")
    assert raised.value.field == "federation.store"
    with pytest.raises(InvalidInputError):
        Federation({"": shared}).search("harbour")
    assert Federation({}).search("harbour") == []

    wrong: Any = "both"
    with pytest.raises(InvalidInputError) as raised:
        Federation({"a": shared}, statistics=wrong)
    assert raised.value.field == "statistics"
    for wrong in (None, [shared], {"a": "path"}, {1: shared}):
        with pytest.raises(TypeError):
            Federation(wrong)

    with Store.open(tmp_path / "german.db", Options(languages=["de"])) as german:
        stores = {"a": shared, "b": german}
        assert len(Federation(stores).search("harbour")) == 1
        with pytest.raises(InvalidInputError):
            Federation(stores, statistics="shared").search("harbour")

    shared.put_vectors("one", [PassageVector("turn:standup#0", array("f", [1, 0]))])
    private.put_vectors("two", [PassageVector("turn:standup#0", array("f", [1, 0]))])
    with pytest.raises(ModelMismatchError):
        Federation({"a": shared, "b": private}).search(Query("harbour", vector=array("f", [1, 0])))


def test_a_closed_store_is_an_error_and_a_running_search_ends_first(shared: Store, private: Store) -> None:
    stores = Federation({"shared": shared, "private": private})
    working = threading.Event()
    finish = threading.Event()
    refused: list[str] = []

    def slow(_: str, passages: list[str]) -> list[int]:
        try:
            private.close()
        except CloseInCallError as error:
            refused.append(type(error).__name__)
        working.set()
        assert finish.wait(timeout=10)
        return [1] * len(passages)

    with ThreadPoolExecutor() as pool:
        search = pool.submit(stores.search_reranked, "harbour fair", slow, 5)
        assert working.wait(timeout=10)
        close = pool.submit(private.close)
        assert not close.done()
        finish.set()
        assert len(search.result(timeout=10)) == 2
        close.result(timeout=10)
    assert refused == ["CloseInCallError"]
    for call in (stores.search, stores.context):
        with pytest.raises(ClosedError):
            call("harbour")
    with pytest.raises(ClosedError):
        stores.render([])
    assert len(shared.search("harbour")) == 1


def test_it_keeps_its_stores(tmp_path: Path) -> None:
    store = Store.open(tmp_path / "a.db")
    store.put_document(Document("a", "The kiln is hot."))
    stores = Federation({"a": store})
    del store
    assert len(stores.search("kiln")) == 1
    del stores
