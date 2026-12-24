"""The memory tool. The tests with the Anthropic SDK are skipped without the group ``integrations``."""

from __future__ import annotations

import asyncio
import json
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import pytest

from memoryd import Filter, Query, Store
from memoryd.integrations.memory_tool import MemoryFiles, MemoryToolError

HEADER = "Here're the files and directories up to 2 levels deep in {}, excluding hidden items and node_modules:\n"
NOTES = "/memories/notes.txt"


@pytest.fixture
def files(store: Store) -> Iterator[MemoryFiles]:
    yield MemoryFiles(store)


def test_the_commands_answer_as_documented(files: MemoryFiles) -> None:
    assert files.execute({"command": "view", "path": "/memories"}) == HEADER.format("/memories") + "0B\t/memories"
    text = "Hello World\nThis is line two\n"
    created = files.execute({"command": "create", "path": NOTES, "file_text": text})
    assert created == f"File created successfully at: {NOTES}"
    assert files.execute({"command": "view", "path": NOTES}) == (
        f"Here's the content of {NOTES} with line numbers:\n     1\tHello World\n     2\tThis is line two\n     3\t"
    )
    assert files.execute({"command": "view", "path": NOTES, "view_range": [2, 2]}).endswith(
        "line numbers:\n     2\tThis is line two"
    )
    assert files.execute({"command": "view", "path": NOTES, "view_range": [2, -1]}).endswith("line two\n     3\t")

    replace = {"command": "str_replace", "path": NOTES, "old_str": "World", "new_str": "Quillhaven"}
    assert files.execute(replace) == (
        "The memory file has been edited. Here is the snippet showing the change (with line numbers):\n"
        "     1\tHello Quillhaven\n     2\tThis is line two\n     3\t"
    )
    assert "Hello \n" in files.execute({"command": "str_replace", "path": NOTES, "old_str": "Quillhaven"}) + "\n"

    insert = {"command": "insert", "path": NOTES, "insert_line": 1, "insert_text": "In between\n"}
    assert files.execute(insert) == f"The file {NOTES} has been edited."
    files.execute({"command": "insert", "path": NOTES, "insert_line": 0, "insert_text": "First"})
    files.execute({"command": "insert", "path": NOTES, "insert_line": 4, "insert_text": "Last"})
    assert files.view(NOTES).splitlines()[1:] == [
        "     1\tFirst",
        "     2\tHello ",
        "     3\tIn between",
        "     4\tThis is line two",
        "     5\tLast",
        "     6\t",
    ]

    rename = {"command": "rename", "old_path": NOTES, "new_path": "/memories/archive/notes.txt"}
    assert files.execute(rename) == f"Successfully renamed {NOTES} to /memories/archive/notes.txt"
    assert files.execute({"command": "delete", "path": "/memories/archive"}) == "Successfully deleted /memories/archive"
    assert files.view("/memories/") == HEADER.format("/memories") + "0B\t/memories"


def test_directories(files: MemoryFiles) -> None:
    for path, size in (
        ("a.md", 5),
        ("sub/b.md", 1536),
        ("sub/deep/c.md", 20480),
        (".hidden", 1),
        ("node_modules/x", 1),
    ):
        files.create(f"/memories/{path}", "x" * size)
    assert files.view("/memories") == HEADER.format("/memories") + (
        "21.5K\t/memories\n5B\t/memories/a.md\n21.5K\t/memories/sub/\n1.5K\t/memories/sub/b.md\n"
        "20.0K\t/memories/sub/deep/"
    )
    assert files.view("/memories/sub/deep").endswith("20.0K\t/memories/sub/deep\n20.0K\t/memories/sub/deep/c.md")

    files.rename("/memories/sub", "/memories/moved/here")
    assert files.view("/memories/moved/here/deep/c.md").endswith("x" * 100)
    with pytest.raises(MemoryToolError, match="does not exist"):
        files.view("/memories/sub")
    files.delete("/memories/moved")
    assert "moved" not in files.view("/memories")


@pytest.mark.parametrize(
    ("command", "message"),
    [
        (
            {"command": "view", "path": "/memories/x"},
            "The path /memories/x does not exist. Please provide a valid path.",
        ),
        ({"command": "view", "path": NOTES, "view_range": [3, 1]}, "Error: Invalid `view_range` parameter: [3, 1]"),
        ({"command": "create", "path": NOTES, "file_text": ""}, f"Error: File {NOTES} already exists"),
        ({"command": "create", "path": "/memories/dir", "file_text": ""}, "Error: File /memories/dir already exists"),
        ({"command": "create", "path": "/memories", "file_text": ""}, "Error: File /memories already exists"),
        ({"command": "create", "path": f"{NOTES}/x", "file_text": ""}, f"Error: {NOTES} is a file, not a directory"),
        (
            {"command": "str_replace", "path": "/memories/dir", "old_str": "a", "new_str": "b"},
            "Error: The path /memories/dir does not exist. Please provide a valid path.",
        ),
        (
            {"command": "str_replace", "path": NOTES, "old_str": "four", "new_str": "b"},
            f"No replacement was performed, old_str `four` did not appear verbatim in {NOTES}.",
        ),
        (
            {"command": "str_replace", "path": NOTES, "old_str": "o", "new_str": "b"},
            "No replacement was performed. Multiple occurrences of old_str `o` in lines: 1, 2. "
            "Please ensure it is unique",
        ),
        (
            {"command": "insert", "path": "/memories/x", "insert_line": 0, "insert_text": "a"},
            "Error: The path /memories/x does not exist",
        ),
        (
            {"command": "insert", "path": NOTES, "insert_line": 4, "insert_text": "a"},
            "Error: Invalid `insert_line` parameter: 4. It should be within the range of lines of the file: [0, 3]",
        ),
        ({"command": "delete", "path": "/memories/x"}, "Error: The path /memories/x does not exist"),
        ({"command": "delete", "path": "/memories/"}, "Error: The directory /memories itself cannot be deleted"),
        (
            {"command": "rename", "old_path": "/memories/x", "new_path": "/memories/y"},
            "Error: The path /memories/x does not exist",
        ),
        (
            {"command": "rename", "old_path": "/memories/dir/a", "new_path": NOTES},
            f"Error: The destination {NOTES} already exists",
        ),
        (
            {"command": "rename", "old_path": "/memories/dir", "new_path": "/memories/dir/b"},
            "Error: The destination /memories/dir/b is inside /memories/dir",
        ),
        (
            {"command": "rename", "old_path": "/memories", "new_path": "/memories/b"},
            "Error: The directory /memories itself cannot be renamed",
        ),
        ({"command": "undo", "path": NOTES}, "Error: Unknown command: undo"),
        ({"command": "create", "path": NOTES}, "Error: The command create needs `file_text` of the type str"),
        (
            {"command": "insert", "path": NOTES, "insert_line": "1", "insert_text": "a"},
            "Error: The command insert needs `insert_line` of the type int",
        ),
    ],
)
def test_mistakes_are_explained_and_change_nothing(files: MemoryFiles, command: dict[str, Any], message: str) -> None:
    files.create(NOTES, "one\ntwo\nthree\n")
    files.create("/memories/dir/a", "")
    before = files.view("/memories"), files.view(NOTES)
    with pytest.raises(MemoryToolError) as error:
        files.execute(command)
    assert str(error.value) == message
    assert (files.view("/memories"), files.view(NOTES)) == before


@pytest.mark.parametrize(
    "outside",
    [
        "",
        "/",
        "memories/a",
        "/etc/passwd",
        "/memoriesx/a",
        "/memories/../secrets.env",
        "/memories/a/../../b",
        "/memories/./a",
        "/memories//a",
        "/memories/..",
        "/memories/%2e%2e/a",
        "/memories/%2E%2E%2Fa",
        "/memories/..\\a",
        "/memories\\a",
        "/memories/a\0b",
        "/memories/a\nb",
    ],
)
def test_paths_outside_the_directory_are_refused(files: MemoryFiles, outside: str) -> None:
    files.create(NOTES, "x")
    for command in (
        {"command": "view", "path": outside},
        {"command": "create", "path": outside, "file_text": "x"},
        {"command": "str_replace", "path": outside, "old_str": "x", "new_str": "y"},
        {"command": "insert", "path": outside, "insert_line": 0, "insert_text": "x"},
        {"command": "delete", "path": outside},
        {"command": "rename", "old_path": outside, "new_path": "/memories/new"},
        {"command": "rename", "old_path": NOTES, "new_path": outside},
    ):
        with pytest.raises(MemoryToolError, match="Error: The path"):
            files.execute(command)
    assert files.view("/memories").count("\n") == 2


def test_files_belong_to_a_collection_and_are_searched(store: Store) -> None:
    noor, bram, odd = MemoryFiles(store, "noor"), MemoryFiles(store, "bram"), MemoryFiles(store, "noor:/memories")
    noor.create("/memories/color.md", "Prefers turquoise")
    bram.create("/memories/color.md", "Prefers magenta")
    odd.create("/memories/color.md", "Prefers beige")
    assert "turquoise" in noor.view("/memories/color.md")
    assert "magenta" in bram.view("/memories/color.md")
    assert noor.view("/memories").count("color.md") == 1
    [hit] = store.search(Query("turquoise", filter=Filter(collections=["noor"])))
    assert (hit.title, hit.text) == ("color.md", "Prefers turquoise")
    noor.clear()
    assert "magenta" in bram.view("/memories/color.md") and "beige" in odd.view("/memories/color.md")
    assert store.search(Query("turquoise")) == []


def test_parallel_edits_are_all_kept(files: MemoryFiles) -> None:
    files.create(NOTES, "")
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(lambda number: files.insert(NOTES, 0, f"line {number}"), range(40)))
    assert sum(f"line {number}\n" in files.view(NOTES) + "\n" for number in range(40)) == 40


def test_it_answers_like_the_file_system_tool_of_the_sdk(store: Store, tmp_path: Path) -> None:
    pytest.importorskip("anthropic")
    from anthropic.lib.tools import ToolError
    from anthropic.tools import BetaLocalFilesystemMemoryTool

    from memoryd.integrations.anthropic import MemorydMemoryTool

    commands: list[dict[str, Any]] = [
        {"command": "create", "path": NOTES, "file_text": "one\ntwo\nthree\nfour\nfive\nsix\n"},
        {"command": "create", "path": "/memories/sub/a.md", "file_text": "no newline"},
        {"command": "view", "path": NOTES},
        {"command": "view", "path": NOTES, "view_range": [2, 3]},
        {"command": "view", "path": NOTES, "view_range": [2, -1]},
        {"command": "str_replace", "path": NOTES, "old_str": "four", "new_str": "4"},
        {"command": "str_replace", "path": NOTES, "old_str": "e", "new_str": "3"},
        {"command": "str_replace", "path": NOTES, "old_str": "nothing", "new_str": "3"},
        {"command": "insert", "path": NOTES, "insert_line": 6, "insert_text": "seven\n"},
        {"command": "insert", "path": "/memories/sub/a.md", "insert_line": 1, "insert_text": "more"},
        {"command": "view", "path": NOTES},
        {"command": "view", "path": "/memories/sub/a.md"},
        {"command": "rename", "old_path": "/memories/sub", "new_path": "/memories/other"},
        {"command": "view", "path": "/memories/other/a.md"},
        {"command": "delete", "path": NOTES},
        {"command": "delete", "path": "/memories/other"},
    ]
    mistakes: list[dict[str, Any]] = [
        {"command": "view", "path": "/memories/x"},
        {"command": "create", "path": NOTES, "file_text": ""},
        {"command": "delete", "path": "/memories/x"},
        {"command": "rename", "old_path": "/memories/x", "new_path": "/memories/y"},
        {"command": "insert", "path": NOTES, "insert_line": 9, "insert_text": ""},
        {"command": "view", "path": "/memories/../x"},
    ]

    def answer(tool: Any, command: dict[str, Any]) -> Any:
        try:
            return tool.call(command)
        except ToolError as error:
            return ToolError, str(error)

    ours, theirs = MemorydMemoryTool(store), BetaLocalFilesystemMemoryTool(str(tmp_path / "files"))
    assert ours.to_dict() == theirs.to_dict() == {"type": "memory_20250818", "name": "memory"}
    for command in commands:
        assert answer(ours, command) == answer(theirs, command), command
    for tool in (ours, theirs):
        tool.call({"command": "create", "path": NOTES, "file_text": "x"})
        for command in mistakes:
            assert isinstance(answer(tool, command), tuple), command
        assert tool.clear_all_memory() == "All memory cleared"


def test_the_tool_runner_works_with_it(store: Store) -> None:
    anthropic = pytest.importorskip("anthropic")
    httpx2 = pytest.importorskip("httpx2")
    from memoryd.integrations.anthropic import AsyncMemorydMemoryTool, MemorydMemoryTool

    calls = [
        {"command": "create", "path": NOTES, "file_text": "Noor prefers email."},
        {"command": "view", "path": "/memories/nothing"},
    ]

    def answer(request: Any) -> Any:
        last = json.loads(request.content)["messages"][-1]["content"]
        # The first request has the text of the user, the second one the results of the tool.
        if isinstance(last, str):
            stop_reason = "tool_use"
            content: list[dict[str, Any]] = [
                {"type": "tool_use", "id": f"toolu_{number}", "name": "memory", "input": call}
                for number, call in enumerate(calls)
            ]
        else:
            results.append(last)
            stop_reason = "end_turn"
            content = [{"type": "text", "text": "Done"}]
        body = {
            "id": f"msg_{stop_reason}",
            "type": "message",
            "role": "assistant",
            "model": "stub",
            "content": content,
            "stop_reason": stop_reason,
            "stop_sequence": None,
            "usage": {"input_tokens": 1, "output_tokens": 1},
        }
        return httpx2.Response(200, json=body)

    results: list[Any] = []
    arguments: Any = {"model": "stub", "max_tokens": 10, "max_iterations": 3}
    arguments["messages"] = [{"role": "user", "content": "Remember it"}]
    with httpx2.Client(transport=httpx2.MockTransport(answer)) as http:
        client = anthropic.Anthropic(api_key="unused", http_client=http)
        client.beta.messages.tool_runner(tools=[MemorydMemoryTool(store, "sync")], **arguments).until_done()

    async def run() -> None:
        async with httpx2.AsyncClient(transport=httpx2.MockTransport(answer)) as http:
            client = anthropic.AsyncAnthropic(api_key="unused", http_client=http)
            tool = AsyncMemorydMemoryTool(store, "async")
            await client.beta.messages.tool_runner(tools=[tool], **arguments).until_done()
            assert await tool.clear_all_memory() == "All memory cleared"

    asyncio.run(run())
    assert results[0] == results[1]
    created, missing = results[0]
    assert (created["content"], created.get("is_error")) == (f"File created successfully at: {NOTES}", None)
    assert "does not exist" in str(missing["content"]) and missing["is_error"] is True
    assert "Noor prefers email." in MemoryFiles(store, "sync").view(NOTES)
