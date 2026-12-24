"""Closing a store while its calls wait for functions of the caller.

A mistake here is not a wrong result but two sides that wait for each other, so every case runs in a process of its own
that is killed when it does not end.
"""

from __future__ import annotations

import json
import subprocess
import sys
import textwrap
from pathlib import Path
from typing import Any

PRELUDE = """
import asyncio, io, json, sys, threading, time
from array import array
from concurrent.futures import ThreadPoolExecutor
from memoryd import *
from memoryd.compat.mem0 import AsyncMemory, Memory

path = sys.argv[1]
vector = array("f", [1, 2])
heron = Document("a", "One heron.")

class Embedder:
    model = "m"

    def __init__(self, work):
        self.work = work

    def embed_passages(self, texts):
        self.work()
        return [vector for _ in texts]

    def embed_query(self, text):
        return vector

class AsyncEmbedder(Embedder):
    async def embed_passages(self, texts):
        await asyncio.sleep(0.05)
        await self.work()
        return [vector for _ in texts]

def name(call):
    try:
        call()
    except Exception as error:
        return type(error).__name__
    return "done"
"""


def run(tmp_path: Path, code: str) -> Any:
    """Runs code that ends with ``print(json.dumps(...))``."""
    command = [sys.executable, "-c", PRELUDE + textwrap.dedent(code), str(tmp_path / "memory.db")]
    result = subprocess.run(command, capture_output=True, text=True, timeout=20)
    assert result.stderr == ""
    return json.loads(result.stdout)


def test_a_function_cannot_close_the_store_that_has_called_it(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        seen = []

        def attempt(*_):
            seen.append(name(store.close))

        def redact(text):
            if text.startswith("close"):
                attempt()
            return text

        class File(io.BytesIO):
            def write(self, data):
                attempt()
                return super().write(data)

        store = Store.open(path, Options(redaction=redact))
        store.put_document(heron)
        store.put_document(Document("b", "close"))
        store.observe([Observation("a", "b", ValueObject("close"))])
        store.embed_pending(Embedder(attempt))
        store.search_reranked("heron", lambda _, passages: attempt() or [1] * len(passages), 5)
        store.export(io.BufferedWriter(File(), 1))
        assert store.stats().documents == 2
        # Unless it handles the error, the call fails with it.
        seen.append(name(lambda: store.search_reranked("heron", lambda *_: store.close(), 5)))
        store.close()
        seen.append(name(store.stats))
        print(json.dumps([sorted(set(seen[:-1])), len(seen) > 6, seen[-1]]))
        """,
    )
    assert seen == [["CloseInCallError"], True, "ClosedError"]


def test_the_end_of_a_block_waits_for_functions_in_other_threads(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        working = threading.Event()
        seen = []

        def work():
            working.set()
            # Long enough for the main thread to wait in close, without holding what this one needs.
            for _ in range(20):
                time.sleep(0.01)
                assert len(store.search(Query("heron", vector=vector))) == 1
            seen.append(name(store.close))

        with ThreadPoolExecutor() as pool:
            with Store.open(path) as store:
                store.put_document(heron)
                embedded = pool.submit(store.embed_pending, Embedder(work))
                working.wait()
            seen += [embedded.done(), embedded.result(), name(store.stats)]
        print(json.dumps(seen))
        """,
    )
    assert seen[0] == "CloseInCallError" and seen[2:] == [1, "ClosedError"]


def test_a_memory_waits_for_an_embedder_that_needs_the_event_loop(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        async def main():
            started = asyncio.Event()

            async def work():
                started.set()
                await asyncio.sleep(0.05)

            async with AsyncMemory(path, embedder=AsyncEmbedder(work)) as memory:
                added = asyncio.create_task(memory.add("One", user_id="noor"))
                await started.wait()
            return [len((await added)["results"]), name(memory.store.stats)]

        print(json.dumps(asyncio.run(main())))
        """,
    )
    assert seen == [1, "ClosedError"]


def test_a_cancelled_call_does_not_keep_the_block_from_ending(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        async def main():
            started = asyncio.Event()

            async def work():
                started.set()
                await asyncio.sleep(0.05)

            async with AsyncMemory(path, embedder=AsyncEmbedder(work)) as memory:
                added = asyncio.create_task(memory.add("One", user_id="noor"))
                await started.wait()
                added.cancel()
            return [added.cancelled(), name(memory.store.stats)]

        print(json.dumps(asyncio.run(main())))
        """,
    )
    assert seen == [True, "ClosedError"]


def test_closing_a_memory_in_the_event_loop_is_refused_instead_of_blocking_it(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        async def main():
            started = asyncio.Event()
            attempted = asyncio.Event()

            async def work():
                started.set()
                await attempted.wait()

            memory = AsyncMemory(path, embedder=AsyncEmbedder(work))
            added = asyncio.create_task(memory.add("One", user_id="noor"))
            await started.wait()
            seen = [name(memory.close)]
            attempted.set()
            seen.append(len((await added)["results"]))
            await memory.add("Two", user_id="noor")
            return [*seen, name(memory.close), name(memory.store.stats)]

        print(json.dumps(asyncio.run(main())))
        """,
    )
    assert seen == ["RuntimeError", 1, "done", "ClosedError"]


def test_an_embedder_cannot_close_its_memory(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        seen = []

        async def main():
            async def work():
                seen.append(name(memory.close))
                try:
                    await asyncio.to_thread(memory.close)
                except CloseInCallError as error:
                    seen.append(type(error).__name__)

            memory = AsyncMemory(path, embedder=AsyncEmbedder(work))
            await memory.add("One", user_id="noor")
            await asyncio.to_thread(memory.close)

        asyncio.run(main())
        with Memory(path, embedder=Embedder(lambda: seen.append(name(memory.close)))) as memory:
            memory.add("Two", user_id="noor")
        print(json.dumps(seen))
        """,
    )
    assert seen == ["CloseInCallError"] * 3


def test_a_redaction_function_can_read_and_write_in_every_write(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        seen = []

        def redact(text):
            if text != "go":
                return text
            # The store does not have yet what this is called for.
            seen.append(store.stats().documents)
            store.put_document(Document(f"log{len(seen)}", "x"))
            return "gone"

        with Store.open(path, Options(redaction=redact)) as store:
            store.observe([Observation("a", "b", ValueObject("go"))])
            store.put_entity(Entity("e", "go"))
            store.put_document(Document("d", "go"))
            store.put_turns("t", [Turn("user", "go")])
            seen += [store.entity("e").name, store.stats().documents]
        print(json.dumps(seen))
        """,
    )
    assert seen == [0, 1, 2, 4, "gone", 5]


def test_during_an_import_a_write_to_the_same_file_is_busy(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        seen = []
        exported = io.BytesIO()
        with Store.open(path + ".source") as source:
            source.put_document(heron)
            source.export(exported)
        exported.seek(0)

        def redact(text):
            seen.append([name(lambda: other.put_document(Document("b", "x"))), other.stats().documents])
            return text

        with Store.open(path, Options(busy_timeout=0.02)) as other:
            with Store.import_(path, exported, Options(redaction=redact)) as imported:
                print(json.dumps([seen[0], imported.stats().documents]))
        """,
    )
    assert seen == [["BusyError", 0], 1]
