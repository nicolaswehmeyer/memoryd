"""The mem0 interface, along the quickstarts of mem0 with other data. ``test_compat_mem0_contract.py`` compares both."""

from __future__ import annotations

import asyncio
import re
from array import array
from collections.abc import Iterator
from datetime import date, timedelta
from pathlib import Path
from typing import Any

import pytest

from memoryd import Document, Options, Query, Store
from memoryd.compat import UnsupportedError
from memoryd.compat.mem0 import AsyncMemory, Memory

CHAT = [
    {"role": "user", "content": "Hi, I'm Noor. I love climbing and chess."},
    {"role": "assistant", "content": "Hey Noor! I'll remember your hobbies."},
]
NOOR = {"user_id": "noor"}


@pytest.fixture
def memory(path: Path) -> Iterator[Memory]:
    with Memory(path) as memory:
        yield memory


def texts(result: dict[str, Any]) -> list[str]:
    return sorted(item["memory"] for item in result["results"])


def test_the_quickstart(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("MEMORYD_STORE", raising=False)
    m = Memory()
    added = m.add(CHAT, user_id="noor", metadata={"topic": "hobbies"})
    ids = [item.pop("id") for item in added["results"]]
    assert added["results"] == [
        {"memory": message["content"], "event": "ADD", "actor_id": None, "role": message["role"]} for message in CHAT
    ]

    [result] = m.search("Does she play chess?", filters=NOOR)["results"]
    assert result.keys() == {
        "id",
        "memory",
        "hash",
        "metadata",
        "score",
        "created_at",
        "updated_at",
        "user_id",
        "role",
    }
    assert (result["id"], result["memory"], result["user_id"]) == (ids[0], CHAT[0]["content"], "noor")
    assert result["metadata"] == {"topic": "hobbies"}
    assert 0.1 <= result["score"] <= 1
    assert result["created_at"] == result["updated_at"]

    assert m.get(ids[0]) == {**result, "score": None}
    assert m.get("unknown") is None
    assert m.update(memory_id=ids[0], text="I gave up chess for sailing.") == {
        "message": "Memory updated successfully!"
    }
    changed = m.get(ids[0])
    assert changed is not None
    assert changed["memory"] == "I gave up chess for sailing."
    assert changed["metadata"] == {"topic": "hobbies"}
    assert changed["updated_at"] > changed["created_at"] == result["created_at"]
    assert texts(m.search("climbing", filters=NOOR, threshold=0.2)) == []

    first, second = m.history(ids[0])
    assert re.fullmatch("[0-9a-f-]{36}", first.pop("id")) and second.pop("id")
    same = {
        "memory_id": ids[0],
        "created_at": result["created_at"],
        "is_deleted": False,
        "actor_id": None,
        "role": "user",
    }
    assert first == {
        **same,
        "old_memory": None,
        "new_memory": CHAT[0]["content"],
        "event": "ADD",
        "updated_at": result["created_at"],
    }
    assert second == {
        **same,
        "old_memory": CHAT[0]["content"],
        "new_memory": "I gave up chess for sailing.",
        "event": "UPDATE",
        "updated_at": changed["updated_at"],
    }

    assert m.delete(ids[1]) == {"message": "Memory deleted successfully!"}
    assert texts(m.get_all(filters=NOOR)) == ["I gave up chess for sailing."]
    assert m.delete_all(user_id="noor") == {"message": "Memories deleted successfully!"}
    assert m.get_all(filters=NOOR) == {"results": []}
    m.close()
    assert (tmp_path / "memory.db").exists()


def test_the_chat_loop_of_the_readme(memory: Memory) -> None:
    def answer(message: str) -> str:
        found = memory.search(query=message, filters=NOOR, top_k=3)
        known = "\n".join(f"- {entry['memory']}" for entry in found["results"])
        messages = [
            {"role": "system", "content": f"Answer from these memories:\n{known}"},
            {"role": "user", "content": message},
            {"role": "assistant", "content": f"Noted {message.split()[-1]}"},
        ]
        memory.add(messages, user_id="noor")
        return known

    assert answer("My sister lives in Quillhaven") == ""
    assert answer("Where does my sister live?") == "- My sister lives in Quillhaven"
    assert not any("Answer from" in text for text in texts(memory.get_all(filters=NOOR)))


def test_the_path_can_come_from_the_environment(path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("MEMORYD_STORE", str(path))
    with Memory() as memory:
        memory.add("One", user_id="noor")
    with Memory.from_config({"path": path}) as memory:
        assert texts(memory.get_all(filters=NOOR)) == ["One"]


def test_a_question_without_a_common_word_gets_the_latest_memories(memory: Memory) -> None:
    question = "What do you know about me?"
    assert memory.search(question, filters=NOOR) == {"results": []}
    memory.add("I love climbing", user_id="noor", metadata={"topic": "hobbies"})
    memory.add("My sister lives in Quillhaven", user_id="noor")
    memory.add("Bram plays chess", user_id="bram")
    found = memory.search(question, filters=NOOR, explain=True)["results"]
    assert [item["memory"] for item in found] == ["My sister lives in Quillhaven", "I love climbing"]
    assert {item["score"] for item in found} == {0.0}
    assert texts(memory.search(question, filters=NOOR, top_k=1)) == ["My sister lives in Quillhaven"]
    assert texts(memory.search(question, filters={**NOOR, "topic": "hobbies"})) == ["I love climbing"]
    assert memory.search(question, filters=NOOR, threshold=0.2) == {"results": []}


class Colours:
    """Knows that two words mean the same."""

    model = "colours@1"

    def __init__(self) -> None:
        self.texts: list[str] = []

    def embed_passages(self, texts: list[str]) -> list[array[float]]:
        self.texts += texts
        return [self.embed_query(text) for text in texts]

    def embed_query(self, text: str) -> array[float]:
        red = any(word in text.lower() for word in ("red", "crimson"))
        return array("f", [1, 0] if red else [0, 1])


def test_an_embedder_finds_memories_by_meaning(path: Path) -> None:
    embedder = Colours()
    with Memory(path, embedder=embedder) as memory:
        [added, _] = memory.add(
            [{"role": "user", "content": "The door is crimson"}, {"role": "user", "content": "It rains"}],
            user_id="noor",
        )["results"]
        [found] = memory.search("Anything red?", filters=NOOR)["results"]
        assert (found["memory"], found["score"]) == ("The door is crimson", 1.0)
        assert 0 < memory.search("rains", filters=NOOR)["results"][0]["score"] <= 1
        memory.update(added["id"], text="The door is blue")
        assert embedder.texts == ["The door is crimson", "It rains", "The door is blue"]
        assert memory.search("Anything red?", filters=NOOR) == {"results": []}
        assert memory.search("Anything red?", filters={"user_id": "bram"}) == {"results": []}


def test_an_embedder_can_be_asynchronous(path: Path) -> None:
    class Remote:
        """Uses threads itself, so the ones of the store must not take them all."""

        model = "colours@1"
        min_similarity = 0.7
        local = Colours()

        async def embed_passages(self, texts: list[str]) -> list[array[float]]:
            return await asyncio.to_thread(self.local.embed_passages, texts)

        async def embed_query(self, text: str) -> array[float]:
            return await asyncio.to_thread(self.local.embed_query, text)

    async def run(memory: AsyncMemory, first: int) -> None:
        await asyncio.gather(*(memory.add(f"Crimson {first + number}", user_id="noor") for number in range(100)))
        found = await memory.search("Anything red?", filters=NOOR, top_k=500)
        assert len(found["results"]) == first + 100

    memory = AsyncMemory(path, embedder=Remote())
    asyncio.run(run(memory, 0))
    # Another event loop.
    asyncio.run(run(memory, 100))
    assert memory.store.stats().vector_min_similarity == 0.7
    memory.close()
    assert len(Remote.local.texts) == 200


def test_ids_scope_memories(memory: Memory) -> None:
    memory.add("Noor prefers vegetarian food", user_id="noor", agent_id="diet", run_id="r1")
    memory.add("Noor prefers window seats", user_id="noor", agent_id="travel")
    memory.add("Bram prefers aisle seats", user_id="bram", agent_id="travel")
    memory.add("Always confirm preferred dates", agent_id="travel")

    def prefers(**filters: str) -> list[str]:
        assert texts(memory.get_all(filters=filters)) == texts(memory.search("preferred", filters=filters))
        return texts(memory.get_all(filters=filters))

    assert prefers(user_id="noor") == ["Noor prefers vegetarian food", "Noor prefers window seats"]
    assert prefers(user_id="noor", agent_id="diet") == ["Noor prefers vegetarian food"]
    assert prefers(run_id="r1") == ["Noor prefers vegetarian food"]
    assert prefers(user_id="bram", run_id="r1") == []
    assert len(prefers(agent_id="travel")) == 3
    assert prefers(user_id="somebody") == []

    memory.delete_all(user_id="noor", agent_id="travel")
    assert prefers(user_id="noor") == ["Noor prefers vegetarian food"]
    memory.delete_all(user_id="noor")
    assert prefers(user_id="noor") == []
    assert len(prefers(agent_id="travel")) == 2


@pytest.mark.parametrize("other", ["a&user_id=b", "a%26user_id%3Db", "a/b", "A", "ä", "a*"])
def test_ids_with_special_characters_stay_apart(memory: Memory, other: str) -> None:
    memory.add("The first secret", user_id="a")
    memory.add("The second secret", user_id=other)
    assert texts(memory.search("secret", filters={"user_id": "a"})) == ["The first secret"]
    assert texts(memory.search("secret", filters={"user_id": other})) == ["The second secret"]
    assert texts(memory.get_all(filters={"user_id": "b"})) == []


def test_ids_are_checked(memory: Memory) -> None:
    memory.add("One", user_id=" 7 ")
    assert texts(memory.get_all(filters={"user_id": 7})) == ["One"]
    for wrong in ("", " ", "a b"):
        with pytest.raises(ValueError, match="Invalid user_id"):
            memory.add("x", user_id=wrong)
    with pytest.raises(ValueError, match="At least one of"):
        memory.add("x")
    with pytest.raises(ValueError, match="filters must contain at least one of"):
        memory.search("x", filters={"topic": "a"})
    with pytest.raises(ValueError, match="reset"):
        memory.delete_all()
    with pytest.raises(ValueError, match="Use filters="):
        memory.search("x", user_id="noor")
    with pytest.raises(ValueError, match="Use filters="):
        memory.get_all(user_id="noor")
    with pytest.raises(UnsupportedError, match="name the scope"):
        memory.get_all(filters={"user_id": "*"})


def test_identity_cannot_come_from_metadata(memory: Memory) -> None:
    with pytest.warns(UserWarning, match="user_id"):
        [added] = memory.add("One", user_id="noor", metadata={"user_id": "bram", "topic": "a"})["results"]
    with pytest.warns(UserWarning, match="agent_id"):
        memory.update(added["id"], metadata={"agent_id": "x"})
    assert memory.get_all(filters={"user_id": "bram"}) == {"results": []}
    [item] = memory.get_all(filters=NOOR)["results"]
    assert item["metadata"] == {"topic": "a"} and "agent_id" not in item


@pytest.mark.parametrize(
    ("filters", "expected"),
    [
        ({"topic": "work"}, "ac"),
        ({"topic": ["work", "home"]}, "abc"),
        ({"topic": {"ne": "work"}}, "b"),
        ({"topic": {"in": ["home"]}}, "b"),
        ({"topic": {"nin": ["home"]}}, "ac"),
        ({"priority": {"gt": 5}}, "c"),
        ({"priority": {"gte": 5, "lt": 9}}, "a"),
        ({"priority": {"lte": 5}}, "a"),
        ({"priority": {"gt": "5"}}, ""),
        ({"priority": "*"}, "ac"),
        ({"title": {"contains": "Plan"}}, "a"),
        ({"title": {"icontains": "plan"}}, "ab"),
        ({"tags": {"contains": "urgent"}}, "c"),
        ({"role": "user"}, "abc"),
        ({"AND": [{"topic": "work"}, {"priority": {"gte": 9}}]}, "c"),
        ({"OR": [{"topic": "home"}, {"priority": 9}]}, "bc"),
        ({"NOT": [{"topic": "home"}, {"priority": 9}]}, "a"),
        ({"AND": [{"OR": [{"topic": "work"}, {"topic": "home"}]}, {"NOT": [{"priority": 5}]}]}, "bc"),
        ({"unknown": 1}, ""),
    ],
)
def test_filters(memory: Memory, filters: dict[str, Any], expected: str) -> None:
    memory.add("Task a", user_id="noor", metadata={"topic": "work", "priority": 5, "title": "The Plan"})
    memory.add("Task b", user_id="noor", metadata={"topic": "home", "title": "a plan"})
    memory.add("Task c", user_id="noor", metadata={"topic": "work", "priority": 9, "tags": ["urgent"]})
    result = [f"Task {letter}" for letter in expected]
    assert texts(memory.get_all(filters={**NOOR, **filters})) == result
    assert texts(memory.search("task", filters={**NOOR, **filters})) == result


@pytest.mark.parametrize(
    "filters", [{"a": {"like": 1}}, {"a": {"in": 1}}, {"OR": []}, {"AND": {"a": 1}}, {"NOT": [{"a": {"$eq": 1}}]}]
)
def test_wrong_filters_are_noticed_without_any_memory(memory: Memory, filters: dict[str, Any]) -> None:
    with pytest.raises(ValueError):
        memory.search("x", filters={**NOOR, **filters})


def test_a_filter_leaves_room_for_what_passes_it(memory: Memory) -> None:
    others = [{"role": "user", "content": f"Something else {number}"} for number in range(1500)]
    memory.add(others, user_id="noor")
    memory.add([{"role": "user", "content": "quartz quartz quartz"}] * 150, user_id="noor", metadata={"number": 1})
    memory.add("A longer text that mentions quartz only once", user_id="noor", metadata={"number": -1})
    [found] = memory.search("quartz", filters={**NOOR, "number": {"lt": 0}}, top_k=5)["results"]
    assert found["metadata"] == {"number": -1}


def test_limits_and_scores(memory: Memory) -> None:
    for number in range(30):
        memory.add(f"Note {number} about quartz", user_id="noor")
    memory.add("Quartz and feldspar", user_id="noor")
    assert len(memory.get_all(filters=NOOR)["results"]) == 20
    assert len(memory.get_all(filters=NOOR, top_k=100)["results"]) == 31
    assert len(memory.search("quartz", filters=NOOR)["results"]) == 20
    assert memory.search("quartz", filters=NOOR, top_k=0) == {"results": []}
    [best] = memory.search("quartz feldspar", filters=NOOR, threshold=0.9, explain=True)["results"]
    assert best["memory"] == "Quartz and feldspar"
    assert best["score_details"].keys() == {"fused", "evidence", "similarity", "confidence"}
    for wrong in (-1, 2.5, True):
        with pytest.raises(ValueError, match="top_k"):
            memory.search("x", filters=NOOR, top_k=wrong)  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="threshold"):
        memory.search("x", filters=NOOR, threshold=1.1)
    with pytest.raises(ValueError, match="Invalid query"):
        memory.search(" ", filters=NOOR)


def test_a_long_message_is_one_memory(memory: Memory) -> None:
    text = "\n\n".join(f"Paragraph {number} is about quartz. " + "More words follow here. " * 30 for number in range(9))
    memory.add(text, user_id="noor")
    [found] = memory.search("quartz", filters=NOOR)["results"]
    assert found["memory"] == text


def test_expired_memories_are_hidden(memory: Memory) -> None:
    today = date.today()
    memory.add("The old offer", user_id="noor", expiration_date=today - timedelta(days=2))
    [kept] = memory.add("The new offer", user_id="noor", expiration_date="2999-01-01")["results"]
    assert texts(memory.search("offer", filters=NOOR)) == ["The new offer"]
    assert texts(memory.get_all(filters=NOOR)) == ["The new offer"]
    assert len(memory.search("offer", filters=NOOR, show_expired=True)["results"]) == 2
    assert len(memory.get_all(filters=NOOR, show_expired=True)["results"]) == 2

    memory.update(kept["id"], expiration_date=None)
    [item] = memory.get_all(filters=NOOR)["results"]
    assert item["expiration_date"] is None
    with pytest.raises(ValueError, match="YYYY-MM-DD"):
        memory.add("x", user_id="noor", expiration_date="tomorrow")


def test_updates(memory: Memory) -> None:
    [added] = memory.add("One", user_id="noor", metadata={"a": 1, "b": 1})["results"]
    memory.update(added["id"], metadata={"b": 2})
    with pytest.warns(DeprecationWarning, match="data"):
        memory.update(added["id"], data="Two")
    item = memory.get(added["id"])
    assert item is not None and (item["memory"], item["metadata"]) == ("Two", {"a": 1, "b": 2})
    assert [row["new_memory"] for row in memory.history(added["id"])] == ["One", "One", "Two"]
    with pytest.raises(ValueError, match="At least one of"):
        memory.update(added["id"])
    with pytest.raises(ValueError, match="not found"):
        memory.update("unknown", text="x")
    with pytest.raises(ValueError, match="not found"):
        memory.delete("unknown")


def test_messages(memory: Memory) -> None:
    result = memory.add(
        [
            {"role": "user", "content": "Hello", "name": "Noor"},
            {"role": "assistant", "content": [{"type": "text", "text": "Two"}, {"type": "text", "text": "parts"}]},
            {"role": "assistant", "content": None, "tool_calls": []},
            {"role": "system", "content": "Be nice"},
        ],
        run_id="r1",
    )
    assert [(item["memory"], item["actor_id"]) for item in result["results"]] == [
        ("Hello", "Noor"),
        ("Two parts", None),
    ]
    assert texts(memory.get_all(filters={"run_id": "r1", "actor_id": "Noor"})) == ["Hello"]
    assert memory.add([], user_id="noor") == {"results": []}
    assert texts(memory.add({"role": "user", "content": "One"}, user_id="noor")) == ["One"]
    with pytest.raises(ValueError, match="messages must be"):
        memory.add(5, user_id="noor")  # type: ignore[arg-type]
    image = {"role": "user", "content": [{"type": "image_url", "image_url": {"url": "https://example.com/a.png"}}]}
    with pytest.raises(UnsupportedError, match="not text"):
        memory.add([image], user_id="noor")


def test_an_extractor_makes_the_memories_and_the_messages_are_kept(path: Path) -> None:
    seen = []

    def extract(messages: list[dict[str, Any]]) -> list[str]:
        seen.append(messages)
        return ["Name is Noor", "Enjoys climbing"]

    with Memory(path, extractor=extract) as memory:
        result = memory.add([{"role": "system", "content": "x"}, *CHAT], user_id="noor", metadata={"topic": "a"})
        assert seen == [CHAT]
        assert [item.keys() for item in result["results"]] == [{"id", "memory", "event"}] * 2
        assert texts(memory.get_all(filters=NOOR)) == ["Enjoys climbing", "Name is Noor"]
        assert texts(memory.search("chess", filters=NOOR, threshold=0.2)) == []

        source = memory.store.document(result["results"][0]["id"]).metadata["_memoryd"]["messages"]
        assert [turn.text for turn in memory.store.turns(source)] == [message["content"] for message in CHAT]

        memory.add("Word for word", user_id="noor", infer=False)
        assert memory.add([{"role": "system", "content": "x"}], user_id="noor") == {"results": []}
        assert len(seen) == 1
        assert "Word for word" in texts(memory.get_all(filters=NOOR))

        for item in memory.get_all(filters=NOOR)["results"]:
            memory.delete(item["id"])
        memory.delete_all(user_id="noor")
        stats = memory.store.stats()
        assert (stats.documents, stats.conversations) == (0, 0)


def test_nothing_of_a_user_is_left_after_deleting_everything(path: Path) -> None:
    with Memory(path) as memory:
        memory.add("The word is xylophone", user_id="noor-9", agent_id="helper")
        [item] = memory.get_all(filters={"user_id": "noor-9"})["results"]
        memory.update(item["id"], text="The word is marimba")
        memory.delete_all(user_id="noor-9")
    content = path.read_bytes()
    assert not any(word in content for word in (b"xylophone", b"marimba", b"noor-9"))


def test_the_history_ends_with_the_deletion(memory: Memory) -> None:
    [added] = memory.add("One", user_id="noor")["results"]
    memory.delete(added["id"])
    assert memory.history(added["id"]) == []


def test_other_content_of_the_store_is_left_alone(memory: Memory) -> None:
    memory.store.put_document(Document("notes/a.md", "Quartz is a mineral.", collection="notes"))
    memory.store.put_turns("chat", [])
    memory.add("Noor collects quartz", user_id="noor")
    assert texts(memory.search("quartz", filters=NOOR)) == ["Noor collects quartz"]
    assert memory.get("notes/a.md") is None and memory.get("chat") is None
    with pytest.raises(ValueError, match="not found"):
        memory.delete("notes/a.md")
    memory.reset()
    assert memory.get_all(filters=NOOR) == {"results": []}
    assert memory.store.stats().documents == 1
    assert len(memory.store.search(Query("quartz"))) == 1


def test_the_redaction_does_not_hide_memories_from_their_user(path: Path) -> None:
    with Memory(path, options=Options(redaction=lambda text: text.replace("noor", "[name]"))) as memory:
        memory.add("One of noor", user_id="noor", agent_id="a")
        for filters in (NOOR, {"agent_id": "a"}, {**NOOR, "agent_id": "a"}):
            [item] = memory.get_all(filters=filters)["results"]
            assert (item["memory"], item["user_id"]) == ("One of [name]", "noor")
        memory.delete_all(user_id="noor")
        assert memory.store.stats().documents == 0


def test_secrets_are_redacted_as_in_the_store(path: Path) -> None:
    with Memory(path, options=Options(redaction=lambda text: text.replace("hunter2", "[secret]"))) as memory:
        [added] = memory.add("The password is hunter2", user_id="noor")["results"]
        assert added["memory"] == "The password is [secret]"
        [found] = memory.search("password", filters=NOOR)["results"]
        assert found["memory"] == added["memory"]


@pytest.mark.parametrize(
    "arguments",
    [
        {"infer": True},
        {"prompt": "Only names"},
        {"memory_type": "procedural_memory", "agent_id": "a"},
        {"timestamp": 1_700_000_000},
    ],
)
def test_what_needs_a_model_or_the_platform_is_refused(memory: Memory, arguments: dict[str, Any]) -> None:
    with pytest.raises(UnsupportedError):
        memory.add("x", **{"user_id": "noor", **arguments})
    assert memory.store.stats().documents == 0


def test_settings_of_mem0_are_refused(path: Path) -> None:
    with pytest.raises(UnsupportedError, match=r"\['embedder', 'llm'\]"):
        Memory.from_config({"path": path, "llm": {"provider": "openai"}, "embedder": {}})
    assert not path.exists()


def test_the_async_interface(path: Path) -> None:
    async def extract(messages: list[dict[str, Any]]) -> list[str]:
        await asyncio.sleep(0)
        return [message["content"].upper() for message in messages]

    async def run() -> None:
        async with AsyncMemory(path, extractor=extract) as memory:
            results = await asyncio.gather(
                *(
                    memory.add([{"role": "user", "content": f"Message {number}"}], user_id=f"user_{number % 5}")
                    for number in range(25)
                )
            )
            assert all(len(result["results"]) == 1 for result in results)
            found = await asyncio.gather(
                *(memory.search("message", filters={"user_id": f"user_{number}"}) for number in range(5))
            )
            for number, result in enumerate(found):
                assert texts(result) == sorted(f"MESSAGE {other}" for other in range(number, 25, 5))

            memory_id = results[0]["results"][0]["id"]
            await asyncio.gather(*(memory.update(memory_id, metadata={str(number): number}) for number in range(10)))
            item = await memory.get(memory_id)
            assert item is not None and item["metadata"] == {str(number): number for number in range(10)}
            assert len(await memory.history(memory_id)) == 11
            await memory.delete(memory_id)
            await memory.delete_all(user_id="user_1")
            assert await memory.get_all(filters={"user_id": "user_1"}) == {"results": []}
            assert len((await memory.get_all(filters={"user_id": "user_0"}))["results"]) == 4
            with pytest.raises(UnsupportedError):
                await memory.search("x", filters=NOOR, reference_date="2026-01-01")
            await memory.reset()
            assert memory.store.stats().documents == 0

    asyncio.run(run())


def test_an_update_does_not_bring_a_deleted_memory_back(path: Path) -> None:
    async def run() -> None:
        async with AsyncMemory(path) as memory:
            for _ in range(20):
                [added] = (await memory.add("One", user_id="noor"))["results"]
                await asyncio.gather(
                    memory.update(added["id"], text="Two"), memory.delete(added["id"]), return_exceptions=True
                )
                assert await memory.get(added["id"]) is None

    asyncio.run(run())


def test_two_memories_share_a_file(path: Path) -> None:
    with Memory(path) as first, Memory(path) as second, Store.open(path) as store:
        first.add("One", user_id="noor")
        second.add("Two", user_id="noor", agent_id="a")
        assert texts(first.get_all(filters=NOOR)) == texts(second.get_all(filters=NOOR)) == ["One", "Two"]
        assert store.stats().documents == 2
