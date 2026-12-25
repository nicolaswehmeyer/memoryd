from __future__ import annotations

import io
from array import array
from pathlib import Path
from typing import Literal

import pytest

from memoryd import (
    ColumnWeights,
    Document,
    Options,
    PassageItem,
    PassageSizes,
    PassageVector,
    Query,
    RedactionError,
    Store,
    Tuning,
)

SECRET = "Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789"


def text_of(store: Store, reference: str) -> str:
    item = store.open_item(reference)
    assert isinstance(item, PassageItem)
    return item.passage.text


@pytest.mark.parametrize(("redaction", "redacted"), [("default", 1), ("off", 0)])
def test_secrets_are_redacted_unless_redaction_is_off(
    path: Path, redaction: Literal["default", "off"], redacted: int
) -> None:
    with Store.open(path, Options(redaction=redaction)) as store:
        assert store.put_document(Document("a", SECRET)).redacted == redacted
        assert (text_of(store, "doc:a#0") == SECRET) == (redacted == 0)


def test_a_function_redacts_writes_and_imports(path: Path, tmp_path: Path) -> None:
    with Store.open(path, Options(redaction=lambda text: text.replace("Heron", "[project]"))) as store:
        assert store.put_document(Document("a", "Heron starts.")).redacted == 1
        assert text_of(store, "doc:a#0") == "[project] starts."
        export = io.BytesIO()
        store.export(export)
    export.seek(0)
    options = Options(redaction=lambda text: text.replace("[project]", "[name]"))
    with Store.import_(tmp_path / "copy.db", export, options) as copy:
        assert text_of(copy, "doc:a#0") == "[name] starts."


def test_nothing_is_stored_when_the_function_raises(path: Path) -> None:
    results: list[object] = [KeyError("no"), None, "fine"]

    def redact(_: str) -> str:
        result = results.pop(0)
        if isinstance(result, Exception):
            raise result
        return result  # type: ignore[return-value]

    with Store.open(path, Options(redaction=redact)) as store:
        with pytest.raises(KeyError, match="no"):
            store.put_document(Document("a", "x"))
        with pytest.raises(RedactionError):
            store.put_document(Document("a", "x"))
        assert store.stats().documents == 0
        store.put_document(Document("a", "x"))
        assert text_of(store, "doc:a#0") == "fine"


def test_the_tuning_reaches_the_library(path: Path) -> None:
    sizes = PassageSizes(tail=5, target_min=10, target_max=20, max=40)
    with Store.open(path, Options(tuning=Tuning(passages=sizes, ask_gate=2))) as store:
        stored = store.put_document(Document("a", "One heron here.\n\nTwo herons there.\n\nThree herons."))
        assert len(stored.references) > 1
        assert store.search(Query("heron")) == []


@pytest.mark.parametrize(("tuning", "found"), [(Tuning(min_prefix_chars=5), 1), (Tuning(min_prefix_chars=None), 0)])
def test_prefixes_can_be_turned_off(path: Path, tuning: Tuning, found: int) -> None:
    with Store.open(path, Options(tuning=tuning)) as store:
        store.put_document(Document("a", "The heronry is full."))
        assert len(store.search(Query("heron"))) == found


def test_a_similarity_for_the_whole_store_decides_when_a_vector_is_enough(path: Path) -> None:
    with Store.open(path, Options(tuning=Tuning(ask_similarity=0.9))) as store:
        store.put_document(Document("a", "The heron nests in March."))
        store.put_vectors("model", [PassageVector("doc:a#0", array("f", [1, 0]))])
        assert len(store.search(Query("spring", vector=array("f", [1, 0])))) == 1
        assert len(store.search(Query("spring", vector=array("f", [0, 1])))) == 0


def test_every_option_is_accepted(path: Path) -> None:
    tuning = Tuning(
        passages=PassageSizes(tail=1, target_min=2, target_max=3, max=4),
        columns=ColumnWeights(title=1, heading=1, body=1, exact=1, author=1, hints=1),
        saturation=1,
        length_penalty=0.5,
        length_prior=10,
        common_term_share=0.5,
        common_matches=10,
        max_query_terms=5,
        max_matches=1000,
        min_prefix_chars=3,
        min_part_chars=5,
        prefix_weight=1,
        part_weight=1,
        min_collection=10,
        evidence_terms=2,
        ask_gate=0,
        inject_gate=0,
        inject_gate_short=0,
        short_passage=20,
        inject_min_terms=1,
        ask_similarity=0,
        inject_similarity=0,
        other_speakers=1,
        candidates=10,
        candidates_per_source=5,
        graph_edges=2,
    )
    with Store.open(
        str(path), Options(languages=["no", "sv"], busy_timeout=0.5, embed_hints=True, tuning=tuning)
    ) as store:
        assert store.stats().languages == ["no", "sv"]
