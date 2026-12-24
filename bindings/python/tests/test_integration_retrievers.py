"""The retrievers of LangChain and LlamaIndex. Skipped without the packages of the group ``integrations``."""

from __future__ import annotations

import asyncio
from datetime import datetime, timezone

import pytest

from memoryd import Document, Filter, Observation, Query, Store, Turn, ValueObject

MARCH = datetime(2026, 3, 2, 9, tzinfo=timezone.utc)


@pytest.fixture(autouse=True)
def content(store: Store) -> None:
    text = "# Retries\n\nPayments are retried three times."
    store.put_document(Document("retries.md", text, title="Retry policy", collection="heron", time=MARCH))
    store.put_turns("standup", [Turn("user", "We should retry payments later.", author="Tess", time=MARCH)])
    store.observe([Observation("Tess", "works_on", ValueObject("retries"), at=MARCH)])


def test_langchain(store: Store) -> None:
    pytest.importorskip("langchain_core")
    from langchain_core.documents import Document as LangChainDocument
    from langchain_core.runnables import RunnableLambda

    from memoryd.integrations.langchain import MemorydRetriever

    retriever = MemorydRetriever(store=store)
    documents = retriever.invoke("retry payments")
    assert {type(document) for document in documents} == {LangChainDocument}
    found = {document.id: document for document in documents}
    document = found["doc:retries.md#0"]
    assert document.page_content == "# Retries\n\nPayments are retried three times."
    assert 0 < document.metadata["evidence"] <= 1
    assert document.metadata == {
        "evidence": document.metadata["evidence"],
        "confidence": document.metadata["confidence"],
        "source": "retries.md",
        "kind": "document",
        "title": "Retry policy",
        "heading": "Retries",
        "collection": "heron",
        "time": "2026-03-02T09:00:00+00:00",
        "truncated": False,
    }
    assert found["turn:standup#0"].metadata["author"] == "Tess"

    chain = retriever | RunnableLambda(lambda documents: len(documents))
    assert chain.invoke("retry payments") == len(documents)
    assert asyncio.run(retriever.ainvoke("retry payments")) == documents
    assert retriever.invoke("volcano") == []

    limited = MemorydRetriever(store=store, to_query=lambda text: Query(text, limit=1, filter=Filter(kinds=["turn"])))
    assert [document.id for document in limited.invoke("retry payments")] == ["turn:standup#0"]


def test_llama_index(store: Store) -> None:
    pytest.importorskip("llama_index.core")
    from llama_index.core.schema import NodeWithScore, QueryBundle

    from memoryd.integrations.llama_index import MemorydRetriever

    retriever = MemorydRetriever(store)
    nodes = retriever.retrieve("retry payments")
    assert {type(node) for node in nodes} == {NodeWithScore}
    found = {node.node_id: node for node in nodes}
    node = found["doc:retries.md#0"]
    assert node.text == "# Retries\n\nPayments are retried three times."
    assert node.score is not None and 0 < node.score <= 1
    assert node.metadata["title"] == "Retry policy"
    assert [other.node_id for other in asyncio.run(retriever.aretrieve("retry payments"))] == [*found]
    assert retriever.retrieve(QueryBundle("volcano")) == []

    limited = MemorydRetriever(store, to_query=lambda text: Query(text, limit=1, filter=Filter(kinds=["turn"])))
    assert [node.node_id for node in limited.retrieve("retry payments")] == ["turn:standup#0"]


def test_a_turn_that_was_found_beside_another_has_no_score(store: Store) -> None:
    pytest.importorskip("llama_index.core")
    from memoryd.integrations.llama_index import MemorydRetriever

    turns = [Turn("user", "What about the weather in Quillhaven?"), Turn("assistant", "Sunny.")]
    store.put_turns("chat", turns)
    nodes = {node.text: node for node in MemorydRetriever(store).retrieve("weather in Quillhaven")}
    assert nodes[turns[0].text].score and nodes["Sunny."].score is None
    assert "evidence" not in nodes["Sunny."].metadata
