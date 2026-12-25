"""Runs the models in the folder that the environment variable ``MEMORYD_MODELS`` names, one folder for each."""

from __future__ import annotations

import os
import time
from array import array
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import get_args

import pytest

from memoryd_models import LocalEmbedder, LocalReranker, ModelName, download, has

FOLDER = os.environ.get("MEMORYD_MODELS")
pytestmark = pytest.mark.skipif(FOLDER is None, reason="MEMORYD_MODELS names no folder with models")
PASSAGES = ["The train leaves at eight.", "Mira paints the fence blue."]


def there(name: ModelName) -> str:
    """The folder, if it has the model."""
    if FOLDER is None or not has(name, FOLDER):
        pytest.skip(f"the model {name} is not there")
    return FOLDER


def dot(one: array[float], other: array[float]) -> float:
    return sum(a * b for a, b in zip(one, other, strict=True))


@pytest.mark.parametrize("name", [name for name in get_args(ModelName) if name != "reranker"])
def test_an_embedder_puts_the_answer_first(name: ModelName) -> None:
    embedder = LocalEmbedder(name, there(name), threads=2)
    assert not embedder.is_loaded()
    question = embedder.embed_query("When does the train go?")
    assert embedder.is_loaded()
    vectors = embedder.embed_passages(PASSAGES)
    assert question.typecode == "f" and {len(vector) for vector in vectors} == {len(question)}
    assert dot(question, vectors[0]) > dot(question, vectors[1])
    with ThreadPoolExecutor() as pool:
        assert list(pool.map(embedder.embed_passages, [PASSAGES] * 4)) == [vectors] * 4
    embedder.unload()
    assert not embedder.is_loaded()
    assert embedder.embed_query("When does the train go?") == question


def test_a_model_is_let_go_when_nobody_needs_it() -> None:
    embedder = LocalEmbedder("static", there("static"), idle=0.05)
    embedder.embed_query("heron")
    deadline = time.monotonic() + 20
    while embedder.is_loaded():
        assert time.monotonic() < deadline
        time.sleep(0.01)


def test_nothing_is_downloaded_twice() -> None:
    download("static", there("static"))


def test_a_reranker_scores_the_answer_highest() -> None:
    reranker = LocalReranker("reranker", there("reranker"))
    first, second = reranker("When does the train go?", PASSAGES)
    assert first > second


def test_the_store_takes_the_models(tmp_path: Path) -> None:
    memoryd = pytest.importorskip("memoryd")
    embedder = LocalEmbedder("static", there("static"))
    with memoryd.Store.open(tmp_path / "memory.db") as store:
        store.put_documents(memoryd.Document(str(number), text) for number, text in enumerate(PASSAGES))
        assert store.embed_pending(embedder) == 2
        store.put_document(memoryd.Document("later", "The ferry goes at nine."))
        with memoryd.EmbeddingWorker.start(store, embedder) as worker:
            assert worker.wait_until_idle(60)
        stats = store.stats()
        assert (stats.vectors, stats.vector_model) == (3, embedder.model)
        assert stats.vector_min_similarity == embedder.min_similarity
        query = memoryd.Query("Which colour has it?", vector=embedder.embed_query("Which colour has the fence?"))
        assert store.search(query)[0].source == "1"
