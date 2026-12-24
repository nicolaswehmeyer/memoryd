"""Skipped without the packages of the dependency group ``integrations``."""

from __future__ import annotations

import asyncio
import json
from datetime import datetime
from pathlib import Path
from typing import Any, TypedDict

import pytest

from memoryd import Document, Query, Store

pytest.importorskip("langgraph.store.base")

from langgraph.store.base import BaseStore, GetOp, InvalidNamespaceError, Item, PutOp, SearchItem, SearchOp
from langgraph.store.memory import InMemoryStore

from memoryd.integrations.langgraph import MemorydStore

USERS = ("users", "noor")
MEMORIES = (*USERS, "memories")


def keys(items: list[SearchItem]) -> list[str]:
    return sorted(item.key for item in items)


def test_an_item_is_stored_found_changed_and_deleted(store: Store) -> None:
    memories = MemorydStore(store)
    memories.put(MEMORIES, "food", {"text": "I love pizza", "rank": 1, "nested": {"list": [1, None, True]}})
    item = memories.get(MEMORIES, "food")
    assert type(item) is Item
    assert (item.namespace, item.key) == (MEMORIES, "food")
    assert item.value == {"text": "I love pizza", "rank": 1, "nested": {"list": [1, None, True]}}
    assert item.created_at == item.updated_at and item.created_at.tzinfo is not None

    [found] = memories.search(("users",), query="who loves pizza?")
    assert type(found) is SearchItem
    assert (found.key, found.value, found.created_at) == (item.key, item.value, item.created_at)
    assert found.score is not None and 0 < found.score <= 1
    assert memories.search(MEMORIES, query="weather") == []
    [listed] = memories.search(MEMORIES)
    assert listed.score is None

    memories.put(MEMORIES, "food", {"text": "I love plums"})
    changed = memories.get(MEMORIES, "food")
    assert changed is not None and changed.value == {"text": "I love plums"}
    assert changed.updated_at >= changed.created_at == item.created_at
    assert memories.search(MEMORIES, query="pizza") == []

    memories.delete(MEMORIES, "food")
    memories.delete(MEMORIES, "food")
    assert memories.get(MEMORIES, "food") is None
    assert memories.list_namespaces() == []
    assert store.stats().documents == 0


def script(store: Any) -> list[Any]:
    """What both stores have to answer alike, apart from the order of items and of the fields in them."""
    seen: list[Any] = []

    def see(value: Any) -> None:
        if isinstance(value, list) and value and isinstance(value[0], Item):
            value = sorted((item.namespace, item.key, json.dumps(item.value, sort_keys=True)) for item in value)
        elif isinstance(value, Item):
            value = (type(value).__name__, value.namespace, value.key, value.value, sorted(value.dict()))
        seen.append(value)

    store.put(("a", "b"), "k/1", {"n": 1, "tag": "x", "deep": {"n": 1}})
    store.put(("a", "b"), "k:2", {"n": 2, "tag": "y"})
    store.put(("a", "bc"), "ä", {"n": 3, "tag": "x"})
    store.put(("a",), "b", {"n": 4}, index=False)
    store.put(("b", "c", "d"), "k", {"n": 5.5})
    see(store.get(("a", "b"), "k/1"))
    see(store.get(("a",), "b"))
    see(store.get(("a", "b"), "nothing"))
    see(store.search(("a",)))
    see(store.search(("a", "b")))
    see(store.search(()))
    see(store.search(("nothing",)))
    for filter in (
        {"tag": "x"},
        {"tag": "x", "n": 1},
        {"tag": {"$eq": "y"}},
        {"tag": {"$ne": "x"}},
        {"n": {"$gt": 1, "$lte": 3}},
        {"n": {"$gte": 4}},
        {"n": {"$lt": 2}},
        {"deep": {"n": 1}},
        {"deep": {"n": {"$gt": 0}}},
        {"n": {"$gt": 1}, "deep": {"n": 1}},
    ):
        see(store.search((), filter=filter))
    see(len(store.search((), limit=2)))
    see(len(store.search((), limit=10, offset=4)))
    see(store.list_namespaces())
    see(store.list_namespaces(prefix=("a",)))
    see(store.list_namespaces(prefix=("*", "b")))
    see(store.list_namespaces(suffix=("d",)))
    see(store.list_namespaces(suffix=("c", "*")))
    see(store.list_namespaces(max_depth=1))
    see(store.list_namespaces(limit=2, offset=1))
    see(store.batch([PutOp(("z",), "k", {"v": 1}), GetOp(("z",), "k"), PutOp(("z",), "k", {"v": 2})]))
    see(store.batch([GetOp(("z",), "k"), PutOp(("z",), "k", None), SearchOp(("z",))])[0].value)
    see(store.get(("z",), "k"))
    return seen


def test_it_answers_like_the_store_of_langgraph(store: Store) -> None:
    assert script(MemorydStore(store)) == script(InMemoryStore())


def test_users_are_kept_apart(store: Store) -> None:
    memories = MemorydStore(store)
    for user in ("noor", "bram", "noor/2", "Noor"):
        memories.put(("users", user), "secret", {"text": f"The secret of {user}"})
    for user in ("noor", "bram", "noor/2", "Noor"):
        [found] = memories.search(("users", user), query="secret")
        assert found.value == {"text": f"The secret of {user}"}
    assert len(memories.search(("users",), query="secret")) == 4


def test_the_fields_decide_what_is_searched(store: Store) -> None:
    memories = MemorydStore(store, fields=["text", "tags[*]"])
    memories.put(("a",), "1", {"text": "basalt", "tags": ["granite", "gneiss"], "note": "feldspar"})
    memories.put(("a",), "2", {"text": "basalt", "note": "feldspar"}, index=["note"])
    memories.put(("a",), "3", {"text": "basalt"}, index=False)
    assert keys(memories.search(("a",), query="basalt")) == ["1"]
    assert keys(memories.search(("a",), query="gneiss")) == ["1"]
    assert keys(memories.search(("a",), query="feldspar")) == ["2"]
    # The names of the fields are not searched by default.
    everything = MemorydStore(store)
    everything.put(("b",), "1", {"mineral": ["quartz", 42]})
    assert keys(everything.search(("b",), query="quartz")) == ["1"]
    assert everything.search(("b",), query="mineral") == []


def test_a_search_can_be_filtered_and_paged(store: Store) -> None:
    memories = MemorydStore(store)
    memories.batch([PutOp(("a",), str(number), {"text": "some quartz", "n": number}) for number in range(20)])
    pages = [memories.search(("a",), query="quartz", limit=8, offset=offset) for offset in (0, 8, 16)]
    assert [len(page) for page in pages] == [8, 8, 4]
    assert len({item.key for page in pages for item in page}) == 20
    assert keys(memories.search(("a",), query="quartz", filter={"n": {"$gte": 17}}, limit=2, offset=1)) != []
    assert len(memories.search(("a",), query="quartz", filter={"n": {"$gte": 17}}, limit=2, offset=1)) == 2


def test_what_cannot_be_honoured_is_an_error(store: Store) -> None:
    memories = MemorydStore(store)
    with pytest.raises(NotImplementedError):
        memories.put(("a",), "k", {}, ttl=5)
    with pytest.raises(InvalidNamespaceError):
        memories.put((), "k", {})
    with pytest.raises(ValueError, match="Unsupported operator"):
        memories.search(("a",), filter={"n": {"$in": [1]}})
    with pytest.raises(TypeError):
        memories.put(("a",), "k", {"when": datetime.now()})
    assert store.stats().documents == 0


def test_other_content_of_the_store_is_left_alone(store: Store) -> None:
    store.put_document(Document("notes/a.md", "Quartz is a mineral."))
    memories = MemorydStore(store)
    memories.put(("a",), "k", {"text": "quartz"})
    assert keys(memories.search((), query="quartz")) == ["k"]
    assert len(store.search(Query("quartz"))) == 2


def test_it_can_be_used_from_many_tasks(path: Path) -> None:
    async def run() -> None:
        with Store.open(path) as store:
            memories = MemorydStore(store)
            await asyncio.gather(
                *(memories.aput(("users", str(n % 4)), str(n), {"text": f"note {n}"}) for n in range(40))
            )
            found = await asyncio.gather(*(memories.asearch(("users", str(n)), query="note") for n in range(4)))
            assert [len(items) for items in found] == [10, 10, 10, 10]
            assert len(await memories.alist_namespaces()) == 4
            await asyncio.gather(*(memories.adelete(("users", str(n % 4)), str(n)) for n in range(40)))
            assert await memories.alist_namespaces() == []
            assert store.stats().documents == 0

    asyncio.run(run())


def test_a_graph_remembers_between_threads(store: Store) -> None:
    graph = pytest.importorskip("langgraph.graph")

    class State(TypedDict):
        message: str
        known: list[str]

    def remember(state: State, *, store: BaseStore) -> dict[str, Any]:
        found = store.search(MEMORIES, query=state["message"])
        store.put(MEMORIES, str(len(store.search(MEMORIES))), {"text": state["message"]})
        return {"known": [item.value["text"] for item in found]}

    builder = graph.StateGraph(State)
    builder.add_node("remember", remember)
    builder.add_edge(graph.START, "remember")
    compiled = builder.compile(store=MemorydStore(store))
    assert compiled.invoke({"message": "My cat is called Pixel", "known": []})["known"] == []
    assert compiled.invoke({"message": "What is my cat called?", "known": []})["known"] == ["My cat is called Pixel"]


def test_the_tools_of_langmem_work_with_it(store: Store) -> None:
    langmem = pytest.importorskip("langmem")
    memories = MemorydStore(store)
    manage = langmem.create_manage_memory_tool(namespace=("memories",), store=memories)
    search = langmem.create_search_memory_tool(namespace=("memories",), store=memories)
    manage.invoke({"content": "Prefers dark mode", "action": "create"})
    [found] = json.loads(search.invoke({"query": "dark mode"}))
    assert found["value"]["content"] == "Prefers dark mode"
    manage.invoke({"id": found["key"], "action": "delete"})
    assert json.loads(search.invoke({"query": "dark mode"})) == []
