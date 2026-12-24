"""Chat histories of LangChain and the OpenAI Agents SDK. Skipped without the group ``integrations``."""

from __future__ import annotations

import asyncio
from pathlib import Path
from typing import Any

import pytest

from memoryd import Filter, Options, Query, Store


@pytest.mark.filterwarnings("ignore::DeprecationWarning")
def test_langchain_messages_come_back_unchanged(store: Store) -> None:
    pytest.importorskip("langchain_core")
    from langchain_core.messages import AIMessage, HumanMessage, SystemMessage, ToolMessage

    from memoryd.integrations.langchain import MemorydChatMessageHistory

    messages = [
        SystemMessage("Be brief."),
        HumanMessage([{"type": "text", "text": "How is the weather in Quillhaven?"}], name="Noor", id="m1"),
        AIMessage("", tool_calls=[{"name": "weather", "args": {"place": "Quillhaven"}, "id": "c1"}]),
        ToolMessage("Sunny", tool_call_id="c1", additional_kwargs={"cached": True}),
    ]
    history = MemorydChatMessageHistory("noor-1", store)
    other = MemorydChatMessageHistory("noor-2", store)
    assert history.messages == []
    history.add_messages(messages)
    history.add_ai_message("It is sunny.")
    other.add_user_message("Hello")
    assert history.messages == [*messages, AIMessage("It is sunny.")]
    assert asyncio.run(history.aget_messages()) == history.messages
    assert MemorydChatMessageHistory("noor-1", store).messages == history.messages

    [hit, *_] = store.search(Query("Quillhaven", filter=Filter(collections=[history.collection])))
    assert hit.text == "How is the weather in Quillhaven?"

    asyncio.run(history.aclear())
    assert history.messages == []
    assert other.messages == [HumanMessage("Hello")]


ITEMS: list[Any] = [
    {"role": "user", "content": "What is the capital of Freedonia?"},
    {"type": "reasoning", "id": "r1", "summary": [], "encrypted_content": "gAAA=="},
    {"type": "function_call", "call_id": "c1", "name": "look_up", "arguments": '{"country": "Freedonia"}'},
    {"type": "function_call_output", "call_id": "c1", "output": "Fredville"},
    {
        "type": "message",
        "id": "m1",
        "role": "assistant",
        "status": "completed",
        "content": [{"type": "output_text", "text": "It is Fredville.", "annotations": []}],
    },
]


def test_a_session_of_the_agents_sdk(store: Store) -> None:
    pytest.importorskip("agents")
    from agents import Session, SQLiteSession
    from agents.memory import SessionSettings

    from memoryd.integrations.openai_agents import MemorydSession

    async def script(session: Session) -> list[Any]:
        seen: list[Any] = [await session.get_items(), await session.pop_item()]
        await session.add_items(ITEMS[:1])
        await session.add_items([])
        await session.add_items(ITEMS[1:])
        seen += [await session.get_items(limit) for limit in (None, 2, 100, 0)]
        seen += [await session.pop_item(), await session.get_items()]
        await session.clear_session()
        return [*seen, await session.get_items()]

    async def run() -> None:
        session = MemorydSession("s1", store)
        assert isinstance(session, Session)
        assert await script(session) == await script(SQLiteSession("s1"))

        await session.add_items(ITEMS)
        other = MemorydSession("s2", store, SessionSettings(limit=1))
        assert await other.get_items() == []
        await other.add_items(ITEMS)
        assert await other.get_items() == ITEMS[-1:]
        await other.clear_session()
        assert await session.get_items() == ITEMS

        [hit, *_] = store.search(Query("Fredville", filter=Filter(collections=[session.collection])))
        assert hit.text == "It is Fredville."

    asyncio.run(run())


def test_no_item_is_taken_twice(path: Path) -> None:
    pytest.importorskip("agents")
    from memoryd.integrations.openai_agents import MemorydSession

    async def run() -> None:
        with Store.open(path) as store:
            sessions = [MemorydSession("s1", store) for _ in range(4)]
            items: list[Any] = [{"role": "user", "content": f"Message {number}"} for number in range(20)]
            await asyncio.gather(*(sessions[n % 4].add_items([item]) for n, item in enumerate(items)))
            taken: list[Any] = await asyncio.gather(*(sessions[n % 4].pop_item() for n in range(24)))
            contents = [item["content"] for item in taken if item is not None]
            assert sorted(contents) == sorted(item["content"] for item in items)

    asyncio.run(run())


def test_the_redaction_of_the_store_applies_to_items(tmp_path: Path) -> None:
    pytest.importorskip("agents")
    from memoryd.integrations.openai_agents import MemorydSession

    item: Any = {"role": "user", "content": "The key is AKIA" + "ABCDEFGHIJKLMNOP"}

    async def stored(options: Options) -> Any:
        with Store.open(tmp_path / f"{options.redaction}.db", options) as store:
            session = MemorydSession("s1", store)
            await session.add_items([item])
            return (await session.get_items())[0]

    assert asyncio.run(stored(Options()))["content"] == "The key is [redacted:key]"
    assert asyncio.run(stored(Options(redaction="off"))) == item


def test_an_agent_runs_with_a_session(store: Store) -> None:
    pytest.importorskip("agents")
    from agents import Agent, Model, ModelResponse, RunConfig, Runner, Usage
    from openai.types.responses import ResponseOutputMessage, ResponseOutputText

    from memoryd.integrations.openai_agents import MemorydSession

    seen: list[int] = []

    class Stub(Model):
        async def get_response(self, system_instructions: Any, input: Any, *_: Any, **__: Any) -> ModelResponse:
            seen.append(len(input))
            text = ResponseOutputText(type="output_text", text=f"Answer {len(seen)}", annotations=[])
            message = ResponseOutputMessage(
                type="message", id=f"m{len(seen)}", role="assistant", status="completed", content=[text]
            )
            return ModelResponse(output=[message], usage=Usage(), response_id=None)

        def stream_response(self, *_: Any, **__: Any) -> Any:
            raise NotImplementedError

    async def run() -> None:
        agent = Agent(name="Helper", model=Stub())
        session = MemorydSession("s1", store)
        config = RunConfig(tracing_disabled=True)
        first = await Runner.run(agent, "Hello", session=session, run_config=config)
        second = await Runner.run(agent, "And again", session=session, run_config=config)
        assert (first.final_output, second.final_output) == ("Answer 1", "Answer 2")
        assert seen == [1, 3]
        assert len(await session.get_items()) == 4

    asyncio.run(run())
