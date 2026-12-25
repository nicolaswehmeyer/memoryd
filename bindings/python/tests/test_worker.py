"""Vectors in the background.

The cases that end a worker run in a process of their own, like those of ``test_closing.py``: a mistake there is not a
wrong result but two sides that wait for each other, or a crash.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import textwrap
import threading
import time
from array import array
from pathlib import Path
from typing import Any

import pytest

from memoryd import (
    Document,
    Embedder,
    EmbeddingWorker,
    Hint,
    InvalidInputError,
    ItemOrigin,
    Options,
    Query,
    Store,
    Turn,
    WorkerOptions,
)

QUICK = WorkerOptions(delay=0.001, interval=0.02)

PRELUDE = """
import json, os, signal, sys, threading, time
from array import array
from concurrent.futures import ThreadPoolExecutor
from memoryd import *

path = sys.argv[1]
working = threading.Event()

class Model:
    model = "m"

    def __init__(self, work):
        self.work = work

    def embed_passages(self, texts):
        working.set()
        self.work()
        return [array("f", [1, 2]) for _ in texts]

def slow():
    for _ in range(20):
        time.sleep(0.01)

def name(call):
    try:
        return call()
    except BaseException as error:
        return type(error).__name__

def start(work):
    store = Store.open(path)
    store.put_document(Document("a", "One heron."))
    worker = EmbeddingWorker.start(store, Model(work))
    assert working.wait(10)
    return store, worker
"""


def run(tmp_path: Path, code: str) -> Any:
    """Runs code that ends with ``print(json.dumps(...))``."""
    command = [sys.executable, "-c", PRELUDE + textwrap.dedent(code), str(tmp_path / "memory.db")]
    result = subprocess.run(command, capture_output=True, text=True, timeout=20)
    assert (result.stderr, result.returncode) == ("", 0)
    return json.loads(result.stdout)


class Boats:
    """Knows one word, and can be slow or broken."""

    model = "boats"
    min_similarity = 0.9

    def __init__(self) -> None:
        self.pause = 0.0
        self.error: Exception | None = None
        self.seen: list[str] = []

    def embed_passages(self, texts: list[str]) -> list[array[float]]:
        time.sleep(self.pause)
        if self.error is not None:
            raise self.error
        self.seen += texts
        return [self.embed_query(text) for text in texts]

    def embed_query(self, text: str) -> array[float]:
        return array("f", [1, text.count("boat")])


def test_a_write_does_not_wait_and_the_text_is_found_meanwhile(store: Store) -> None:
    boats = Boats()
    boats.pause = 0.4
    embedder: Embedder = boats
    with EmbeddingWorker.start(store, embedder, QUICK) as worker:
        start = time.monotonic()
        store.put_turns("a", [Turn("user", "The boat is red.")])
        assert time.monotonic() - start < 0.3
        assert len(store.search("boat")) == 1
        assert worker.wait_until_idle(60)
        # It may have seen the write before the store had counted it, and then looks once more.
        while not worker.status().is_idle:
            assert time.monotonic() - start < 60
            time.sleep(0.001)
        status = worker.status()
        assert (status.embedded, status.last_error) == (1, None)
    stats = store.stats()
    assert (stats.vectors, stats.vector_min_similarity) == (1, 0.9)
    assert len(store.search(Query("vessel", vector=array("f", [1, 1])))) == 1


def test_writes_from_other_threads_and_other_users_of_the_file_are_noticed(store: Store, path: Path) -> None:
    def write(name: str) -> None:
        for number in range(20):
            store.put_turns(name, [Turn("user", f"Boat {number}.")])

    with EmbeddingWorker.start(store, Boats(), QUICK) as worker, Store.open(path) as other:
        writers = [threading.Thread(target=write, args=(f"c{number}",)) for number in range(4)]
        for writer in writers:
            writer.start()
        for writer in writers:
            writer.join()
        assert worker.wait_until_idle(60)
        assert store.stats().vectors == 80
        other.put_turns("other", [Turn("user", "One more boat.")])
        deadline = time.monotonic() + 60
        while store.stats().vectors < 81:
            assert time.monotonic() < deadline
            time.sleep(0.005)


def test_a_model_that_fails_is_tried_again(store: Store) -> None:
    boats = Boats()
    boats.error = KeyError("out of paint")
    store.put_turns("a", [Turn("user", "The boat is red.")])
    with EmbeddingWorker.start(store, boats, QUICK) as worker:
        assert not worker.wait_until_idle(0.2)
        assert "out of paint" in (worker.status().last_error or "")
        boats.error = None
        assert worker.wait_until_idle(60)
        assert worker.status().last_error is None


def test_a_failure_ends_no_worker_however_long_the_pause(store: Store) -> None:
    boats = Boats()
    boats.error = KeyError("out of paint")
    store.put_document(Document("a", "One boat."))
    with EmbeddingWorker.start(store, boats, WorkerOptions(delay=1e19, interval=1e19)) as worker:
        deadline = time.monotonic() + 60
        while worker.status().last_error is None:
            assert time.monotonic() < deadline
        assert not worker.wait_until_idle(0.05)
        assert "out of paint" in (worker.stop().last_error or "")


def test_a_change_of_the_hints_is_embedded_again(path: Path) -> None:
    boats = Boats()
    with Store.open(path, Options(embed_hints=True)) as store, EmbeddingWorker.start(store, boats, QUICK) as worker:
        [reference] = store.put_turns("a", [Turn("user", "It is red.")]).references
        assert worker.wait_until_idle(60)
        store.put_hints([Hint(ItemOrigin(reference), "boat")])
        assert worker.wait_until_idle(60)
        assert boats.seen == ["It is red.", "It is red.\nboat"]


def test_a_wait_ends_while_somebody_goes_on_writing(store: Store) -> None:
    finish = threading.Event()

    def write() -> None:
        while not finish.wait(0.02):
            store.put_turns("chat", [Turn("user", "One more boat.")])

    writer = threading.Thread(target=write)
    with EmbeddingWorker.start(store, Boats(), WorkerOptions(delay=0.1, interval=0.02)) as worker:
        writer.start()
        try:
            assert all(worker.wait_until_idle(60) for _ in range(10))
        finally:
            finish.set()
            writer.join()


def test_a_stopped_worker_is_not_idle_and_keeps_its_status(store: Store) -> None:
    store.put_document(Document("a", "One boat."))
    worker = EmbeddingWorker.start(store, Boats())
    assert worker.wait_until_idle(60)
    assert worker.stop() == worker.stop() == worker.status()
    store.put_document(Document("b", "Two boats."))
    assert worker.status().embedded == 1
    assert not worker.wait_until_idle(60)
    assert len(store.pending_vectors(10)) == 1


def test_closing_the_store_ends_the_worker(path: Path) -> None:
    store = Store.open(path)
    store.put_document(Document("a", "One boat."))
    boats = Boats()
    worker = EmbeddingWorker.start(store, boats, WorkerOptions(interval=3600))
    assert worker.wait_until_idle(60)
    store.close()
    worker.stop()
    assert worker.status().embedded == 1
    late = EmbeddingWorker.start(store, boats)
    assert not late.wait_until_idle(60)


def test_arguments_are_checked(store: Store) -> None:
    for options, field in [(WorkerOptions(delay=-1), "delay"), (WorkerOptions(interval=float("nan")), "interval")]:
        with pytest.raises(InvalidInputError) as raised:
            EmbeddingWorker.start(store, Boats(), options)
        assert raised.value.field == field
    with EmbeddingWorker.start(store, Boats()) as worker, pytest.raises(InvalidInputError, match="^invalid patience: "):
        worker.wait_until_idle(-1)
    wrong: Any = object()
    with pytest.raises(AttributeError):
        EmbeddingWorker.start(store, wrong)
    wrong = Boats()
    wrong.min_similarity = "high"
    with pytest.raises(TypeError):
        EmbeddingWorker.start(store, wrong)


@pytest.mark.parametrize("end", ["worker.stop()", "store.close()", "del worker", "with worker: pass"])
def test_whoever_ends_it_waits_for_the_step_without_keeping_the_interpreter(tmp_path: Path, end: str) -> None:
    seen = run(
        tmp_path,
        f"""
        done = []
        store, worker = start(lambda: slow() or done.append(1))
        {end}
        seen = len(done)
        store.close()
        with Store.open(path) as store:
            print(json.dumps([seen, store.stats().vectors]))
        """,
    )
    assert seen == [1, 1]


@pytest.mark.parametrize("work", ["slow", "lambda: slow() or 1 / 0", "lambda: worker.stop() or slow()"])
def test_the_interpreter_exits_while_the_model_works(tmp_path: Path, work: str) -> None:
    assert run(tmp_path, f"store, worker = start({work})\nprint(json.dumps(1))") == 1


def test_the_interpreter_exits_while_the_worker_waits_for_text(tmp_path: Path) -> None:
    code = "store, worker = start(slow)\nworker.wait_until_idle(10)\nprint(json.dumps(worker.status().embedded))"
    assert run(tmp_path, code) == 1


def test_an_embedder_can_use_its_worker_and_not_close_its_store(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        seen = []

        def work():
            slow()
            seen.append(name(store.close))
            seen.append(worker.status().embedded)
            seen.append(name(worker.stop).embedded)

        store, worker = start(work)
        seen.append(worker.stop().embedded)
        store.close()
        print(json.dumps(seen))
        """,
    )
    assert seen == ["CloseInCallError", 0, 0, 1]


def test_a_stop_in_one_thread_ends_the_wait_in_another(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        with ThreadPoolExecutor() as pool:
            done = []
            store, worker = start(lambda: slow() or done.append(1))
            waiting = pool.submit(worker.wait_until_idle, 3600)
            stops = [pool.submit(lambda: (worker.stop().embedded, len(done))) for _ in range(3)]
            print(json.dumps([[stop.result(10) for stop in stops], waiting.result(10)]))
        store.close()
        """,
    )
    assert seen == [[[1, 1]] * 3, False]


@pytest.mark.skipif(os.name == "nt", reason="needs a signal from another thread")
def test_a_wait_can_be_interrupted(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        # A process that was started in the background of a shell ignores it.
        signal.signal(signal.SIGINT, signal.default_int_handler)
        finish = threading.Event()
        store, worker = start(finish.wait)
        threading.Timer(0.1, os.kill, (os.getpid(), signal.SIGINT)).start()
        seen = name(lambda: worker.wait_until_idle(3600))
        finish.set()
        worker.stop()
        store.close()
        print(json.dumps(seen))
        """,
    )
    assert seen == "KeyboardInterrupt"


@pytest.mark.skipif(not hasattr(os, "fork"), reason="needs fork")
def test_a_fork_does_not_wait_for_a_thread_it_does_not_have(tmp_path: Path) -> None:
    seen = run(
        tmp_path,
        """
        import warnings
        warnings.simplefilter("ignore", DeprecationWarning)
        store, worker = start(slow)
        child = os.fork()
        if child == 0:
            sys.exit(7)
        status = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
        worker.stop()
        store.close()
        print(json.dumps(status))
        """,
    )
    assert seen == 7
