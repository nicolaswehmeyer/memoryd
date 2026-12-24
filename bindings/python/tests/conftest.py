from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path

import pytest

from memoryd import Store


@pytest.fixture(autouse=True)
def every_store_is_closed(tmp_path: Path) -> Iterator[None]:
    """Fails a test that leaves a store open, which only Windows would notice, and only when the file is deleted.

    SQLite keeps a log next to a store until its last user closes it.
    """
    yield
    assert [file.name for file in tmp_path.rglob("*-wal")] == [], "the test has left a store open"


@pytest.fixture
def path(tmp_path: Path) -> Path:
    return tmp_path / "memory.db"


@pytest.fixture
def store(path: Path) -> Iterator[Store]:
    with Store.open(path) as store:
        yield store
