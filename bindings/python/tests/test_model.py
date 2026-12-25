from __future__ import annotations

import threading
from array import array
from collections.abc import Callable, Iterable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import numpy as np
import pytest

from memoryd import Document, Embedder, InvalidInputError, ModelError, Query, Reranker, Store, Turn


class Letters:
    """Counts two letters."""

    model = "letters@1"

    def __init__(self) -> None:
        self.batches: list[list[str]] = []

    def embed_passages(self, texts: list[str]) -> list[array[float]]:
        self.batches.append(texts)
        return [self.embed_query(text) for text in texts]

    def embed_query(self, text: str) -> array[float]:
        return array("f", [1 + text.count("a"), 1 + text.count("e")])


def test_pending_passages_are_embedded_in_batches(store: Store) -> None:
    store.put_turns("chat", [Turn("user", f"Note {number}", author="Mira") for number in range(300)])
    letters = Letters()
    embedder: Embedder = letters
    assert store.embed_pending(embedder) == 300
    assert len(letters.batches) > 1 and letters.batches[0][0] == "Mira: Note 0"
    assert store.embed_pending(letters) == 0
    assert store.vector_model() == "letters@1"

    question = "a bird in spring"
    assert store.search(question) == []
    assert store.search(Query(question, vector=letters.embed_query(question))) != []


def test_an_embedder_can_return_an_array_with_a_row_for_each_text(store: Store) -> None:
    class Rows(Letters):
        def embed_passages(self, texts: list[str]) -> Any:
            return np.ones((len(texts), 3), dtype=np.float32)

    store.put_documents([Document("a", "One heron."), Document("b", "Two herons.")])
    assert store.embed_pending(Rows()) == 2
    assert store.stats().vector_dimension == 3


def test_a_known_similarity_is_recorded_with_the_first_vectors(store: Store) -> None:
    class Measured(Letters):
        min_similarity: float | None = 0.8

    measured = Measured()
    store.put_document(Document("a", "One heron."))
    store.embed_pending(measured)
    assert store.stats().vector_min_similarity == 0.8
    # What the caller has set counts more than what the model says.
    store.set_min_similarity(0.6)
    store.put_document(Document("b", "Two herons."))
    store.embed_pending(measured)
    assert store.stats().vector_min_similarity == 0.6
    store.clear_vectors()
    measured.min_similarity = None
    store.embed_pending(measured)
    assert store.stats().vector_min_similarity is None


def test_a_reranker_decides_the_order_of_the_best_passages(store: Store) -> None:
    texts = ["One heron.", "Two herons there.", "A heron at the lake."]
    store.put_documents(Document(str(number), text) for number, text in enumerate(texts))
    before = [hit.source for hit in store.search("heron")]
    seen = []

    def later_is_better(query: str, passages: list[str]) -> list[int]:
        seen.append((query, len(passages)))
        return list(range(len(passages)))

    hits = store.search_reranked("heron", later_is_better, 2)
    assert seen == [("heron", 2)]
    assert [hit.source for hit in hits] == [before[1], before[0], before[2]]
    assert [hit.scores.reranked for hit in hits] == [1, 0, None]
    assert len(store.search_reranked(Query("heron", limit=1), lambda _, passages: np.zeros(len(passages)), depth=9)) == 1
    with pytest.raises(InvalidInputError):
        store.search_reranked("heron", later_is_better, -1)


def test_what_a_model_raises_is_passed_on_and_nothing_is_stored(store: Store) -> None:
    store.put_document(Document("a", "One heron."))

    class Answers(Letters):
        def __init__(self, answer: Callable[[], Any]) -> None:
            super().__init__()
            self.answer = answer

        def embed_passages(self, texts: list[str]) -> Any:
            return self.answer()

    def fail() -> Any:
        raise KeyError("no")

    def reranker(answer: Callable[[], Iterable[Any]]) -> Reranker:
        return lambda _query, _passages: answer()

    with pytest.raises(KeyError, match="no"):
        store.embed_pending(Answers(fail))
    with pytest.raises(KeyError, match="no"):
        store.search_reranked("heron", reranker(fail), 5)
    with pytest.raises(ModelError):
        store.embed_pending(Answers(list))
    with pytest.raises(TypeError):
        store.embed_pending(Answers(lambda: [[1.0, 2.0]]))
    for scores in ([], [float("nan")]):
        with pytest.raises(ModelError):
            store.search_reranked("heron", reranker(lambda scores=scores: scores), 5)  # type: ignore[misc]
    with pytest.raises(TypeError):
        store.search_reranked("heron", reranker(lambda: ["1"]), 5)
    assert store.stats().vectors == 0


def test_other_threads_read_and_write_while_a_model_works(path: Path) -> None:
    working = threading.Event()
    finish = threading.Event()

    class Slow(Letters):
        def embed_passages(self, texts: list[str]) -> list[array[float]]:
            working.set()
            assert finish.wait(timeout=10)
            return super().embed_passages(texts)

    with Store.open(path) as store, ThreadPoolExecutor() as pool:
        store.put_document(Document("a", "One heron."))
        embedded = pool.submit(store.embed_pending, Slow())
        assert working.wait(timeout=10)
        store.put_document(Document("b", "Two herons."))
        assert len(store.search("heron")) == 2
        finish.set()
        assert embedded.result(timeout=10) == 2


def test_closing_waits_until_everything_is_embedded(path: Path) -> None:
    working = threading.Event()
    finish = threading.Event()

    class Slow(Letters):
        def embed_passages(self, texts: list[str]) -> list[array[float]]:
            working.set()
            assert finish.wait(timeout=10)
            return super().embed_passages(texts)

    with Store.open(path) as store, ThreadPoolExecutor() as pool:
        store.put_document(Document("a", "One heron."))
        embedded = pool.submit(store.embed_pending, Slow())
        assert working.wait(timeout=10)
        close = pool.submit(store.close)
        finish.set()
        assert embedded.result(timeout=10) == 1
        close.result(timeout=10)
