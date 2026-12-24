from __future__ import annotations

import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from pathlib import Path

import pytest

from memoryd import BusyError, ClosedError, Document, Options, Query, Store

HOLD_THE_WRITE_LOCK = """
import sqlite3, sys
database = sqlite3.connect(sys.argv[1], isolation_level=None)
database.execute("BEGIN IMMEDIATE")
print("locked", flush=True)
sys.stdin.read()
database.close()
"""


@contextmanager
def locked(path: Path) -> Iterator[None]:
    """Holds the write lock from another process.

    File locks do not apply between two copies of SQLite in the same one.
    """
    command = [sys.executable, "-c", HOLD_THE_WRITE_LOCK, str(path)]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
        assert process.stdout and process.stdout.readline()
        yield
        process.communicate()


def test_threads_read_while_a_write_waits(store: Store, path: Path) -> None:
    store.put_document(Document("a", "The heron nests in March."))
    with ThreadPoolExecutor() as pool:
        with locked(path):
            write = pool.submit(store.put_document, Document("b", "The heron leaves in October."))
            reads = [pool.submit(store.search, Query("heron")) for _ in range(20)]
            assert [len(read.result(timeout=5)) for read in reads] == [1] * 20
            assert not write.done()
        assert write.result(timeout=10).added == 1
    assert len(store.search(Query("heron"))) == 2


def test_threads_read_during_a_write(path: Path) -> None:
    writing = threading.Event()
    finish = threading.Event()

    def redact(text: str) -> str:
        writing.set()
        assert finish.wait(timeout=10)
        return text

    with Store.open(path, Options(redaction=redact)) as store, ThreadPoolExecutor() as pool:
        write = pool.submit(store.put_document, Document("a", "The heron nests in March."))
        assert writing.wait(timeout=10)
        assert store.search(Query("heron")) == []
        assert store.stats().documents == 0
        finish.set()
        assert write.result(timeout=10).added == 1
        assert len(store.search(Query("heron"))) == 1


def test_many_threads_write(store: Store) -> None:
    with ThreadPoolExecutor(8) as pool:
        stored = pool.map(lambda i: store.put_document(Document(f"d{i}", f"Note {i}")), range(40))
        assert sum(result.added for result in stored) == 40
    assert store.stats().documents == 40


def test_closing_waits_for_running_calls(path: Path) -> None:
    writing = threading.Event()
    finish = threading.Event()

    def redact(text: str) -> str:
        writing.set()
        assert finish.wait(timeout=10)
        return text

    with Store.open(path, Options(redaction=redact)) as store, ThreadPoolExecutor() as pool:
        write = pool.submit(store.put_document, Document("a", "x"))
        assert writing.wait(timeout=10)
        close = pool.submit(store.close)
        with pytest.raises(ClosedError):
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                store.stats()
        assert not close.done()
        finish.set()
        assert write.result(timeout=10).added == 1
        close.result(timeout=10)
        assert not path.with_name(path.name + "-wal").exists()


def test_a_store_locked_by_another_writer_is_busy(path: Path) -> None:
    with Store.open(path, Options(busy_timeout=0.02)) as store:
        with locked(path), pytest.raises(BusyError):
            store.put_document(Document("a", "x"))
        assert store.put_document(Document("a", "x")).added == 1
