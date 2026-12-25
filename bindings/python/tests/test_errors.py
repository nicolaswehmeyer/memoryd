from __future__ import annotations

import io
import pickle
import shutil
import sqlite3
from array import array
from collections.abc import Callable
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

import numpy as np
import pytest

import memoryd
from memoryd import (
    Document,
    Filter,
    MemorydError,
    Observation,
    Options,
    PassageSizes,
    PassageVector,
    Query,
    RelationSpec,
    Store,
    Tuning,
    Turn,
    ValueObject,
)


def raises(expected: type[MemorydError], call: Callable[[], object], /, **attributes: object) -> None:
    with pytest.raises(expected) as raised:
        call()
    assert type(raised.value) is expected and str(raised.value)
    for name, value in attributes.items():
        assert getattr(raised.value, name) == value


def test_each_kind_of_failure_has_an_exception(store: Store, path: Path, tmp_path: Path) -> None:
    store.put_document(Document("a", "Text."))
    raises(memoryd.NotFoundError, lambda: store.source("b"), kind="source", id="b", reference=None)
    raises(memoryd.NotFoundError, lambda: store.entity("b"), kind="entity", id="b")
    raises(memoryd.NotFoundError, lambda: store.open_item("doc:a#7"), kind="item", reference="doc:a#7", part=None)
    piece = PassageVector("doc:a#0", array("f", [1]), part=3)
    raises(memoryd.NotFoundError, lambda: store.put_vectors("m", [piece]), kind="part", reference="doc:a#0", part=3)
    raises(
        memoryd.InvalidInputError,
        lambda: store.put_document(Document("", "x")),
        field="document.id",
        reason="must not be empty",
    )
    raises(memoryd.InvalidReferenceError, lambda: store.open_item("a#1"), reference="a#1")
    raises(
        memoryd.SourceKindMismatchError,
        lambda: store.put_turns("a", [Turn("user", "x")]),
        id="a",
        expected="conversation",
        actual="document",
    )

    def vectors(*numbers: float) -> list[PassageVector]:
        return [PassageVector("doc:a#0", array("f", numbers))]

    store.put_vectors("one", vectors(1, 0))
    raises(memoryd.ModelMismatchError, lambda: store.put_vectors("two", vectors(1, 0)), stored="one", given="two")
    raises(memoryd.DimensionMismatchError, lambda: store.put_vectors("one", vectors(1)), expected=2, given=1)

    text = tmp_path / "text.txt"
    text.write_text("This is a text file and not a database. " * 100)
    raises(memoryd.NotAStoreError, lambda: Store.open(text), path=str(text))
    nowhere = tmp_path / "no" / "folder.db"
    raises(memoryd.StorageError, lambda: Store.open(nowhere), kind="cannot_open", path=str(nowhere))

    export = io.BytesIO()
    store.export(export)
    raises(memoryd.NotEmptyError, lambda: Store.import_(path, io.BytesIO(export.getvalue())), path=str(path))
    target = tmp_path / "target.db"
    raises(memoryd.ImportFailedError, lambda: Store.import_(target, io.BytesIO(b"not json\n")), line=1)
    raises(memoryd.ImportFailedError, lambda: Store.import_(target, io.BytesIO(b"\xff\n")), line=1)
    raises(memoryd.TransferError, lambda: store.backup(text))


def test_a_file_from_a_newer_version_is_refused(path: Path) -> None:
    with Store.open(path) as store:
        supported = store.stats().schema_version
    database = sqlite3.connect(path)
    database.execute("UPDATE meta SET value = 999 WHERE key = 'schema_version'")
    database.commit()
    database.close()
    raises(memoryd.NewerSchemaError, lambda: Store.open(path), found=999, supported=supported)


def test_an_older_store_is_only_upgraded_when_that_is_wanted(path: Path) -> None:
    shutil.copy(Path(__file__).parents[3] / "tests/fixtures/stores/0.1.0.store", path)
    careful = memoryd.Options(upgrade=False)
    raises(memoryd.NeedsUpgradeError, lambda: Store.open(path, careful), found=3, supported=6)
    Store.open(path).close()
    Store.open(path, careful).close()


def test_a_closed_store_refuses_calls(path: Path) -> None:
    with Store.open(path) as store:
        pass
    store.close()
    raises(memoryd.ClosedError, store.stats)


def test_a_block_that_raises_closes_the_store_too(path: Path) -> None:
    with pytest.raises(KeyError), Store.open(path) as store:
        raise KeyError
    raises(memoryd.ClosedError, store.stats)


def test_exceptions_fit_the_builtin_ones_and_can_be_pickled(store: Store) -> None:
    with pytest.raises(LookupError):
        store.source("b")
    with pytest.raises(ValueError):
        store.open_item("nonsense")
    try:
        store.source("b")
    except memoryd.NotFoundError as error:
        copy = pickle.loads(pickle.dumps(error))
        assert type(copy) is memoryd.NotFoundError
        assert (str(copy), copy.kind, copy.id) == (str(error), "source", "b")


def test_a_damaged_file_is_reported_as_such(path: Path) -> None:
    with Store.open(path) as store:
        store.put_document(Document("a", "Herons and lakes. " * 3000))
    data = path.read_bytes()
    path.write_bytes(data[:4096] + b"\xff" * (len(data) - 4096))

    def read() -> None:
        with Store.open(path) as store:
            store.document("a")

    raises(memoryd.StorageError, read, kind="corrupt", path=str(path))


def test_the_limits_of_the_library(store: Store) -> None:
    def refused(call: Callable[[], object], field: str) -> None:
        raises(memoryd.InvalidInputError, call, field=field)

    refused(lambda: store.put_document(Document("a", "x" * (16 * 1024 * 1024 + 1))), "document.text")
    refused(lambda: store.observe([Observation("a", "b", ValueObject("c"), weight=1e13)]), "observation.weight")
    refused(lambda: store.observe([Observation("a", "b", ValueObject(""))]), "observation.object")
    refused(lambda: store.declare_relation(RelationSpec("b", "event", half_life_days=-1)), "relation.half_life_days")
    refused(lambda: store.search(Query("x", min_evidence=float("nan"))), "query.min_evidence")


def test_values_that_make_no_sense_are_refused(store: Store) -> None:
    raises(memoryd.InvalidInputError, lambda: store.pending_vectors(-1), field="limit")
    raises(memoryd.InvalidInputError, lambda: store.search(Query("x", per_source=-1)), field="query.per_source")
    raises(memoryd.InvalidInputError, lambda: store.sources(Filter(), 2**80), field="limit")
    naive = Document("a", "x", time=datetime(2026, 3, 2))
    raises(memoryd.InvalidInputError, lambda: store.put_document(naive), field="timestamp")
    mode: Any = "guess"
    raises(memoryd.InvalidInputError, lambda: store.search(Query("x", mode=mode)), field="query.mode")
    language: Any = "xx"
    raises(memoryd.InvalidInputError, lambda: store.set_languages([language]), field="languages")
    table = np.zeros((2, 2), dtype=np.float32)
    raises(memoryd.InvalidInputError, lambda: store.search(Query("x", vector=table)), field="query.vector")


def test_wrong_types_are_type_errors(store: Store) -> None:
    numbers: Any = [1.0, 2.0]
    calls: list[tuple[Callable[[Any], object], Any]] = [
        (store.source, 1),
        (store.search, 1),
        (store.search, Query("x", vector=np.zeros(2, dtype=np.float64))),
        (store.search, Query("x", vector=numbers)),
        (store.put_document, {"id": "a", "text": "x"}),
        (store.put_document, Document("a", 1)),  # type: ignore[arg-type]
        (store.put_document, Document("a", "x", time="2026-03-02")),  # type: ignore[arg-type]
        (store.put_document, Document("a", "x", metadata=object())),
        (store.set_languages, "en"),
        (store.pending_vectors, 1.5),
        (store.export, None),
    ]
    for call, argument in calls:
        with pytest.raises((TypeError, AttributeError)) as raised:
            call(argument)
        assert not isinstance(raised.value, MemorydError)
    with pytest.raises(TypeError, match="document.text: "):
        store.put_document(Document("a", 1))  # type: ignore[arg-type]


def test_exceptions_of_a_file_object_are_passed_on(store: Store, tmp_path: Path) -> None:
    class Broken:
        def write(self, _: bytes) -> int:
            raise KeyboardInterrupt

        def read(self, _: int = -1) -> bytes:
            raise EOFError("cut off")

    with pytest.raises(KeyboardInterrupt):
        store.export(Broken())
    with pytest.raises(EOFError, match="cut off"):
        Store.import_(tmp_path / "copy.db", Broken())
    text: Any = io.StringIO()
    with pytest.raises(TypeError):
        store.export(text)
    assert store.stats().documents == 0


def test_tuning_is_checked(path: Path) -> None:
    raises(memoryd.InvalidInputError, lambda: Store.open(path, Options(tuning=Tuning(saturation=-1))))
    sizes = PassageSizes(tail=10, target_min=5)
    raises(memoryd.InvalidInputError, lambda: Store.open(path, Options(tuning=Tuning(passages=sizes))))
    raises(memoryd.InvalidInputError, lambda: Store.open(path, Options(busy_timeout=-1)), field="busy_timeout")


def test_times_the_store_cannot_hold(store: Store) -> None:
    late = datetime.max.replace(tzinfo=timezone.utc)
    raises(memoryd.InvalidInputError, lambda: store.put_document(Document("a", "x", time=late)))
