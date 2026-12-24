"""Runs the same calls against mem0 itself, with a stubbed model, and compares the shapes of what comes back.

Skipped without the packages of the dependency group ``integrations``.
"""

from __future__ import annotations

import asyncio
import hashlib
import inspect
import json
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest

from memoryd.compat import mem0 as ours

CHAT = [
    {"role": "user", "content": "Hi, I'm Noor. I love climbing and chess.", "name": "Noor"},
    {"role": "assistant", "content": "Hey Noor! I'll remember your hobbies."},
]
FACTS = ["Name is Noor", "Enjoys climbing and chess"]
NOOR = {"user_id": "noor"}
DIMENSIONS = 256


class Embedder:
    """Words as dimensions, so that texts with common words are similar."""

    def embed(self, text: str, memory_action: str | None = None) -> list[float]:
        vector = [0.01] * DIMENSIONS
        for word in text.lower().replace("?", "").replace(".", "").split():
            vector[int(hashlib.sha256(word.encode()).hexdigest(), 16) % DIMENSIONS] += 1
        return vector

    def embed_batch(self, texts: list[str], memory_action: str | None = None) -> list[list[float]]:
        return [self.embed(text) for text in texts]


class Model:
    def generate_response(self, messages: list[dict[str, str]], **_options: Any) -> str:
        return json.dumps({"memory": [{"text": fact} for fact in FACTS]})


@pytest.fixture
def theirs(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[Any]:
    # Read when the package is imported.
    monkeypatch.setenv("MEM0_TELEMETRY", "False")
    monkeypatch.setenv("MEM0_DIR", str(tmp_path / "mem0"))
    monkeypatch.setenv("OPENAI_API_KEY", "unused")
    yield pytest.importorskip("mem0")


def upstream(cls: Any, folder: Path) -> Any:
    qdrant = {"path": str(folder / "qdrant"), "embedding_model_dims": DIMENSIONS}
    memory = cls.from_config(
        {"vector_store": {"provider": "qdrant", "config": qdrant}, "history_db_path": str(folder / "history.db")}
    )
    memory.embedding_model = Embedder()
    memory.llm = Model()
    return memory


def shape(value: Any) -> Any:
    """Keys and types without values. mem0 lists memories in no particular order, so the shapes in a list are sorted."""
    if isinstance(value, dict):
        return {key: shape(part) for key, part in value.items()}
    if isinstance(value, list):
        return sorted({json.dumps(shape(part), sort_keys=True) for part in value})
    return type(value).__name__


def best(result: dict[str, Any]) -> dict[str, Any]:
    """Without the results after the first, because the two do not find equally many."""
    return {**result, "results": result["results"][:1]}


def record(memory: Any) -> dict[str, Any]:
    calls: dict[str, Any] = {}
    calls["add"] = memory.add(CHAT, user_id="noor", agent_id="helper", metadata={"topic": "hobbies"}, infer=False)
    memory_id = calls["add"]["results"][0]["id"]
    calls["add without metadata"] = memory.add("I live in Quillhaven", user_id="noor", infer=False)
    calls["add with extraction"] = memory.add(CHAT, user_id="bram")
    calls["add with a run"] = memory.add("Call back", run_id="r1", infer=False, expiration_date="2999-01-01")
    calls["search"] = best(memory.search("climbing chess", filters={**NOOR, "topic": "hobbies"}))
    calls["search for an extracted one"] = best(memory.search("climbing chess", filters={"user_id": "bram"}))
    calls["search nobody"] = memory.search("climbing", filters={"user_id": "nobody"})
    calls["get"] = memory.get(memory_id)
    calls["get unknown"] = memory.get("00000000-0000-0000-0000-000000000000")
    calls["get_all"] = memory.get_all(filters={"agent_id": "helper"})
    calls["get_all of a run"] = memory.get_all(filters={"run_id": "r1"})
    calls["update"] = memory.update(memory_id, text="I love sailing")
    calls["get changed"] = memory.get(memory_id)
    calls["history"] = memory.history(memory_id)
    calls["history of the change"] = memory.history(memory_id)[1:]
    calls["events"] = {row["event"]: None for row in memory.history(memory_id)}
    calls["delete"] = memory.delete(memory_id)
    calls["delete_all"] = memory.delete_all(user_id="noor")
    calls["get_all deleted"] = memory.get_all(filters=NOOR)
    calls["reset"] = memory.reset()
    return calls


def test_the_same_calls_return_the_same_shapes(theirs: Any, tmp_path: Path) -> None:
    memory = upstream(theirs.Memory, tmp_path)
    expected = record(memory)
    memory.close()
    with ours.Memory(tmp_path / "memory.db", extractor=lambda _: FACTS) as memory:
        actual = record(memory)
    # Checked against an empty or partial answer of the stub.
    assert expected["search"]["results"] and expected["add with extraction"]["results"]
    assert {name: shape(value) for name, value in actual.items()} == {
        name: shape(value) for name, value in expected.items()
    }


WRONG: dict[str, Any] = {
    "add without a scope": lambda memory: memory.add("x", infer=False),
    "add with a space in the id": lambda memory: memory.add("x", user_id="a b", infer=False),
    "add with a wrong date": lambda memory: memory.add("x", user_id="a", infer=False, expiration_date="soon"),
    "add with a timestamp": lambda memory: memory.add("x", user_id="a", infer=False, timestamp=1),
    "search with a top-level id": lambda memory: memory.search("x", user_id="a"),
    "search without a scope": lambda memory: memory.search("x", filters={"topic": "a"}),
    "search without a query": lambda memory: memory.search(" ", filters=NOOR),
    "search with a wrong limit": lambda memory: memory.search("x", filters=NOOR, top_k=-1),
    "search with a wrong threshold": lambda memory: memory.search("x", filters=NOOR, threshold=2),
    "search with a wrong operator": lambda memory: memory.search("x", filters={**NOOR, "a": {"gt": 1, "like": 1}}),
    "search with a reference date": lambda memory: memory.search("x", filters=NOOR, reference_date=1),
    "get_all with a top-level id": lambda memory: memory.get_all(user_id="a"),
    "get_all without a scope": lambda memory: memory.get_all(),
    "update without a change": lambda memory: memory.update("a"),
    "update of an unknown one": lambda memory: memory.update("00000000-0000-0000-0000-000000000000", text="x"),
    "delete of an unknown one": lambda memory: memory.delete("00000000-0000-0000-0000-000000000000"),
    "delete_all without a scope": lambda memory: memory.delete_all(),
}


def test_the_same_mistakes_are_errors(theirs: Any, tmp_path: Path) -> None:
    exceptions = pytest.importorskip("mem0.exceptions")
    reference = upstream(theirs.Memory, tmp_path)
    with ours.Memory(tmp_path / "memory.db") as memory:
        for name, call in WRONG.items():
            with pytest.raises((ValueError, exceptions.ValidationError)):
                call(reference)
                pytest.fail(f"mem0 accepts: {name}")
            with pytest.raises(ValueError):
                call(memory)
                pytest.fail(f"accepted: {name}")
    reference.close()


def test_the_signatures_are_the_same(theirs: Any) -> None:
    methods = ["add", "search", "get", "get_all", "update", "delete", "delete_all", "history", "reset", "close"]
    for name, only_theirs in (("Memory", set()), ("AsyncMemory", {("add", "llm")})):
        for method in methods:
            reference = inspect.signature(getattr(getattr(theirs, name), method)).parameters
            parameters = inspect.signature(getattr(getattr(ours, name), method)).parameters
            missing = {(method, parameter) for parameter in reference if parameter not in parameters}
            assert missing <= only_theirs
            assert [p for p in parameters if p in reference] == [p for p in reference if p in parameters]
            assert {p: parameters[p].kind for p in parameters} == {
                p: reference[p].kind for p in reference if p in parameters
            }
            defaults = {p: value.default for p, value in parameters.items() if (method, p) != ("add", "infer")}
            for parameter, default in defaults.items():
                if (method, parameter) != ("update", "expiration_date"):
                    assert default == reference[parameter].default, (method, parameter)


def test_the_async_calls_return_the_same_shapes(theirs: Any, tmp_path: Path) -> None:
    async def run(memory: Any) -> dict[str, Any]:
        added = await memory.add(CHAT, user_id="noor", infer=False)
        memory_id = added["results"][0]["id"]
        return {
            "add": added,
            "add with extraction": await memory.add(CHAT, user_id="bram"),
            "search": best(await memory.search("climbing chess", filters=NOOR)),
            "get": await memory.get(memory_id),
            "get_all": await memory.get_all(filters=NOOR),
            "update": await memory.update(memory_id, text="I love sailing"),
            "history": await memory.history(memory_id),
            "delete": await memory.delete(memory_id),
            "delete_all": await memory.delete_all(user_id="noor"),
        }

    async def compare() -> None:
        reference = upstream(theirs.AsyncMemory, tmp_path)
        expected = await run(reference)
        reference.close()
        async with ours.AsyncMemory(tmp_path / "memory.db", extractor=lambda _: FACTS) as memory:
            actual = await run(memory)
        assert expected["search"]["results"]
        assert {name: shape(value) for name, value in actual.items()} == {
            name: shape(value) for name, value in expected.items()
        }

    asyncio.run(compare())
