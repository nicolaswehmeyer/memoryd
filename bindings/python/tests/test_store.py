from __future__ import annotations

import ast
import io
import json
from array import array
from collections.abc import Callable
from dataclasses import asdict, replace
from datetime import datetime, timedelta, timezone
from pathlib import Path
from types import MappingProxyType

import numpy as np
import pytest

import memoryd
from memoryd import (
    Channels,
    ChannelWeights,
    CollectionInfo,
    Context,
    Conversation,
    Deleted,
    DetectedLanguage,
    Document,
    Edge,
    Entity,
    EntityInfo,
    EntityItem,
    EntityObject,
    Filter,
    Fusion,
    ItemOrigin,
    NeighborQuery,
    Observation,
    Observed,
    Options,
    PassageItem,
    PassageSizes,
    PassageVector,
    PendingVector,
    Phrasing,
    Query,
    RelationSpec,
    Rendering,
    RrfFusion,
    SourceInfo,
    SourceOrigin,
    Store,
    Stored,
    Turn,
    Tuning,
    TurnItem,
    ValueObject,
    WeightedFusion,
)

DAY = timedelta(days=1)
MARCH = datetime(2026, 3, 2, 9, 0, 0, 123_000, tzinfo=timezone.utc)


def test_a_document_is_stored_found_opened_and_deleted(store: Store) -> None:
    metadata = {"tags": ["payments"], "nested": {"count": 2, "ratio": 0.5}, "none": None}
    stored = store.put_document(
        Document(
            "notes/retries.md",
            "# Retries\n\nPayments are retried three times with a growing delay.",
            title="Retry policy",
            collection="heron",
            time=MARCH,
            metadata=metadata,
        )
    )
    assert stored == Stored(
        source="notes/retries.md",
        created=True,
        references=["doc:notes/retries.md#0"],
        added=1,
        changed=0,
        unchanged=0,
        removed=0,
        observations_removed=0,
        metadata_changed=False,
        redacted=0,
    )

    [hit] = store.search(Query("how often do we retry payments?"))
    assert hit.reference == "doc:notes/retries.md#0"
    assert (hit.kind, hit.title, hit.heading) == ("document", "Retry policy", "Retries")
    assert (hit.collection, hit.time, hit.role, hit.author) == ("heron", MARCH, None, None)
    assert hit.merged == [] and not hit.truncated
    assert "lexical" in hit.channels
    assert hit.scores.fused > 0 and hit.scores.evidence and hit.scores.evidence <= 1 and hit.scores.similarity is None
    assert asdict(hit)["scores"]["fused"] == hit.scores.fused

    item = store.open_item(hit.reference)
    assert isinstance(item, PassageItem)
    assert item.passage.text.startswith("# Retries")
    assert item.before is None and item.after is None
    assert item.source == store.source("notes/retries.md")
    assert item.source == SourceInfo(
        id="notes/retries.md",
        kind="document",
        title="Retry policy",
        collection="heron",
        created=MARCH,
        updated=MARCH,
        metadata=metadata,
    )

    deleted = store.delete_source("notes/retries.md")
    assert deleted == Deleted(passages=1, turns=0, vectors=0, hints=0, observations=0, entities=0, purged=True)
    assert store.search(Query("payments")) == []


def test_several_documents_are_stored_together_and_read_back_whole(store: Store) -> None:
    text = "# One\n\nHerons.\n\n# Two\n\n" + "Lakes and rivers. " * 100
    first = Document("a", text, title="Birds", collection="nature", time=MARCH, metadata={"n": 1})
    stored = store.put_documents([first, Document("b", "Short.")])
    assert [one.source for one in stored] == ["a", "b"]
    assert store.document("a") == first
    again = store.put_document(store.document("b"))
    assert again.unchanged == 1 and not again.metadata_changed
    assert store.put_document(replace(first, title="Water")).metadata_changed

    with pytest.raises(memoryd.InvalidInputError):
        store.put_documents(iter([Document("c", "x"), Document("", "x")]))
    with pytest.raises(memoryd.NotFoundError):
        store.document("c")
    assert store.put_documents([]) == []


def test_turns_are_added_once(store: Store) -> None:
    turn = Turn("user", "Move the release to Thursday.", author="mira", time=MARCH)
    first = store.put_turns(Conversation("standup", title="Planning", metadata=[1]), [turn])
    assert first.added == 1
    second = store.put_turns("standup", (t for t in [turn, Turn("assistant", "Done.")]))
    assert (second.unchanged, second.added) == (1, 1)

    item = store.open_item("turn:standup#0")
    assert isinstance(item, TurnItem)
    assert (item.turn.role, item.turn.author, item.turn.time) == ("user", "mira", MARCH)
    assert item.turn.text == turn.text
    assert item.after is not None and item.after.text == "Done."
    assert (item.source.kind, item.source.title, item.source.metadata) == ("conversation", "Planning", [1])
    assert store.turns("standup") == [item.turn, item.after]
    [hit, *_] = store.search(Query("release Thursday"))
    assert (hit.kind, hit.role, hit.author) == ("turn", "user", "mira")


def test_times_are_utc_with_milliseconds(store: Store) -> None:
    summer = timezone(timedelta(hours=2))
    for number, (given, expected) in enumerate(
        [
            (datetime(2026, 7, 1, 12, tzinfo=summer), datetime(2026, 7, 1, 10, tzinfo=timezone.utc)),
            (MARCH + timedelta(microseconds=999), MARCH),
            (
                datetime(1969, 12, 31, 23, 59, 59, 999_500, tzinfo=timezone.utc),
                datetime(1969, 12, 31, 23, 59, 59, 999_000, tzinfo=timezone.utc),
            ),
            (datetime(1, 1, 1, tzinfo=timezone.utc), datetime(1, 1, 1, tzinfo=timezone.utc)),
        ]
    ):
        store.put_document(Document(str(number), "x", time=given))
        updated = store.source(str(number)).updated
        assert updated == expected and updated.tzinfo is timezone.utc


def test_sources_and_searches_are_filtered(store: Store) -> None:
    store.put_document(Document("old", "The heron nests early.", collection="birds", time=MARCH - DAY))
    store.put_document(Document("new", "The heron nests late.", collection="birds", time=MARCH))
    store.put_turns("chat", [Turn("user", "Where is the heron?", time=MARCH)])

    def ids(filter: Filter, limit: int = 10) -> list[str]:
        return [source.id for source in store.sources(filter, limit)]

    assert len(ids(Filter())) == 3
    assert ids(Filter(collections=["birds"])) == ["new", "old"]
    assert ids(Filter(collections=["birds"]), limit=1) == ["new"]
    assert ids(Filter(before=MARCH)) == ["old"]
    assert ids(Filter(kinds=["turn"])) == ["chat"]
    assert ids(Filter(after=MARCH, exclude_sources=["chat"])) == ["new"]
    hits = store.search(Query("heron", filter=Filter(kinds=["document"], before=MARCH)))
    assert [hit.source for hit in hits] == ["old"]


def test_sources_are_filtered_by_collection_prefix_and_by_metadata(store: Store) -> None:
    text = "The heron nests early."
    store.put_documents(
        [
            Document("a", text, collection="mira", metadata={"topic": "birds", "year": 2026}),
            Document("b", text, collection="mira/planner", metadata={"topic": "birds"}),
            Document("c", text, collection="mirabel"),
        ]
    )
    store.put_turns(
        Conversation("chat", collection="mira", metadata={"topic": "birds"}),
        [Turn("user", text, metadata={"year": 2026}), Turn("user", f"{text} Again.", metadata={"topic": "none"})],
    )

    def found(filter: Filter) -> list[str]:
        return sorted(hit.reference for hit in store.search(Query("heron", filter=filter)))

    assert found(Filter(collection_prefixes=["mira"])) == ["doc:a#0", "doc:b#0", "turn:chat#0", "turn:chat#1"]
    assert found(Filter(collections=["mirabel"], collection_prefixes=["mira/planner"])) == ["doc:b#0", "doc:c#0"]
    assert found(Filter(metadata=MappingProxyType({"topic": "birds", "year": 2026}))) == ["doc:a#0", "turn:chat#0"]
    assert store.collections(Filter(collection_prefixes=["mira"])) == [
        CollectionInfo(name="mira", sources=2),
        CollectionInfo(name="mira/planner", sources=1),
    ]


def test_hits_become_text_for_a_prompt(store: Store) -> None:
    turns = [
        Turn("user", "Is that a new boat?", author="Olin", time=datetime(2026, 5, 20, 10, 0, tzinfo=timezone.utc)),
        Turn("user", "Repainted the hull last week.", author="Mira", time=datetime(2026, 5, 20, 10, 1, tzinfo=timezone.utc)),
    ]
    store.put_turns(Conversation("c-7", title="Coffee"), turns)
    question = "What did Mira do to the hull?"
    context = store.context(question)
    assert context.text == (
        "## Coffee, Wednesday, 2026-05-20\n"
        "Olin: Is that a new boat?\n"
        "Mira: Repainted the hull last week [2026-05-11 to 2026-05-19]."
    )

    hits = store.search(Query(question).for_context())
    assert store.render(hits) == context
    assert "\nMira (turn:c-7#1): " in store.render(iter(hits), Rendering(references=True)).text
    [beside] = [hit for hit in hits if hit.author == "Olin"]
    assert beside.channels == ["neighbours"] and beside.scores.evidence is None
    assert len(store.search(Query(question, channels=Channels(neighbours=False)))) == 1

    short = store.render(hits, Rendering(budget=100))
    assert len(short.text) <= 100 and len(short.hits) == 1
    assert store.render(hits, Rendering(budget=None)).text == context.text
    assert context.confidence == max(hit.scores.confidence or 0 for hit in hits)
    assert store.render([]) == Context(text="", hits=[], confidence=None)


def test_a_query_can_ask_for_a_least_confidence(store: Store) -> None:
    store.put_turns("chat", [Turn("user", "Which heron nests first?"), Turn("assistant", "The grey one.")])
    query = Query("heron volcano basalt")
    [hit, beside] = store.search(query)
    assert hit.scores.confidence and beside.scores.confidence is None
    assert [sure.reference for sure in store.search(replace(query, min_confidence=hit.scores.confidence))] == [
        hit.reference
    ]
    assert store.search(replace(query, min_confidence=hit.scores.confidence + 0.01)) == []
    assert store.context(replace(query, min_confidence=0.5001)) == Context(text="", hits=[], confidence=None)
    with pytest.raises(memoryd.InvalidInputError, match=r"^invalid query\.min_confidence: "):
        store.search(replace(query, min_confidence=float("nan")))


@pytest.mark.parametrize(("tuning", "weaker"), [(Tuning(), True), (Tuning(other_speakers=1), False)])
def test_a_turn_of_somebody_else_counts_less_when_the_query_names_a_speaker(
    path: Path, tuning: Tuning, weaker: bool
) -> None:
    with Store.open(path, Options(tuning=tuning)) as store:
        said = "I painted the fence."
        store.put_turns("chat", [Turn("user", said, author="Mira"), Turn("user", said, author="Olin")])
        query = Query("What did Mira paint, the fence?", channels=Channels(neighbours=False))
        fused = {hit.author: hit.scores.fused for hit in store.search(query)}
        assert (fused["Olin"] < 0.5 * fused["Mira"]) == weaker


def test_a_query_for_a_context_has_no_budget_and_a_limit_that_fills_it() -> None:
    query = Query("heron", budget=2000, mode="inject").for_context()
    assert query.limit and query == Query("heron", budget=None, mode="inject", limit=query.limit)
    assert query.limit > (Query("heron", budget=1000).for_context().limit or 0)
    assert Query("heron", limit=3).for_context().limit == 3


def test_a_single_turn_is_deleted_and_its_number_is_not_given_again(store: Store) -> None:
    metadata = {"call": {"id": "c1"}}
    store.put_turns("chat", [Turn("user", "One"), Turn("tool", "Two", metadata=metadata)])
    assert [turn.metadata for turn in store.turns("chat")] == [None, metadata]
    assert store.delete_turn("turn:chat#1").turns == 1
    with pytest.raises(memoryd.NotFoundError):
        store.delete_turn("turn:chat#1")
    with pytest.raises(memoryd.InvalidInputError):
        store.delete_turn("doc:a#0")
    assert store.put_turns("chat", [Turn("user", "Three")]).references == ["turn:chat#2"]


def test_a_budget_and_a_limit_can_be_left_open(store: Store) -> None:
    text = ("The heron was seen at the lake. " * 30).strip()
    store.put_documents(Document(f"d{number}", text) for number in range(20))
    assert len(store.search("heron")) < 10
    assert len(store.search(Query("heron", budget=None))) == 10
    assert len(store.search(Query("heron", budget=None, limit=15))) == 15
    assert len(store.search(Query("heron", budget=None, limit=Query.MAX_LIMIT))) == 20
    with pytest.raises(memoryd.InvalidInputError, match=r"^invalid query\.limit: "):
        store.search(Query("heron", limit=Query.MAX_LIMIT + 1))


def test_every_option_of_a_query_reaches_the_library(store: Store) -> None:
    store.put_document(Document("lakes", " ".join(f"The heron was seen at lake number {i}." for i in range(12))))
    store.put_document(Document("other", "Something else entirely."))

    [cut] = store.search(Query("heron", budget=60))
    assert cut.truncated and len(cut.text) <= 60
    assert store.search(Query("heron", limit=0)) == []
    assert store.search(Query("heron", per_source=0)) == []
    assert store.search(Query("heron", mode="inject", min_evidence=1.1)) == []
    assert store.search(Query("heron", channels=Channels(lexical=False))) == []
    assert len(store.search(Query("heron", recent=2, now=MARCH))) == 2

    def fused(fusion: Fusion) -> float:
        [hit] = store.search(Query("heron", fusion=fusion, channels=Channels(recency=False)))
        return hit.scores.fused

    assert fused(RrfFusion()) == pytest.approx(1 / (RrfFusion().k + 1))
    assert fused(Query("").fusion) == fused(WeightedFusion())
    assert fused(RrfFusion(k=1, weights=ChannelWeights(lexical=3))) == pytest.approx(3 / 2)
    assert fused(WeightedFusion(weights=ChannelWeights(lexical=2))) == pytest.approx(2)


def test_vectors_are_stored_searched_and_cleared(store: Store) -> None:
    store.put_document(Document("a", "# Nests\n\nThe heron nests in March.", title="Birds"))
    store.put_document(Document("b", "Invoices are due on Friday."))
    pending = store.pending_vectors(10)
    assert len(pending) == 2 and len(store.pending_vectors(1)) == 1
    assert pending[0] == PendingVector(
        reference="doc:a#0",
        part=0,
        title="Birds",
        heading="Nests",
        role=None,
        author=None,
        text=pending[0].text,
        hints=None,
        text_to_embed=f"Birds\n{pending[0].text}",
    )

    # Every second number of a larger array, and the standard library's array.
    strided = np.array([1, 9, 0, 9], dtype=np.float32)[::2]
    store.put_vectors(
        "model", [PassageVector("doc:a#0", strided), PassageVector("doc:b#0", array("f", [0, 1]), part=0)]
    )
    assert store.pending_vectors(10) == []
    spring = memoryview(array("f", [2, 0]))
    assert len(store.search(Query("spring", vector=spring))) == 2
    assert store.search(Query("spring", vector=spring, mode="inject")) == []
    store.set_min_similarity(0.9)
    assert store.stats().vector_min_similarity == 0.9
    [strict] = store.search(Query("spring", vector=spring, mode="inject"))
    assert strict.reference == "doc:a#0" and strict.scores.confidence
    store.set_min_similarity(None)
    assert store.vector_model() == "model"
    [hit] = store.search(Query("spring", vector=spring, min_similarity=0.9))
    assert hit.reference == "doc:a#0"
    assert hit.scores.similarity == pytest.approx(1)

    store.put_vectors("model", [PassageVector("doc:b#0", array("f", [0, 0]))])
    assert store.pending_vectors(10) == [], "zeros are stored"
    with pytest.raises(memoryd.InvalidInputError, match=r"^invalid query\.vector: "):
        store.search(Query("x", vector=array("f", [0, 0])))

    stats = store.stats()
    assert (stats.vectors, stats.vector_model, stats.vector_dimension) == (2, "model", 2)
    assert store.clear_vectors() == 2
    assert store.stats().vector_model is None and store.vector_model() is None
    with pytest.raises(memoryd.InvalidInputError, match="^invalid similarity: "):
        store.set_min_similarity(0.5)


def test_the_graph_keeps_states_events_and_origins(store: Store) -> None:
    store.put_entity(Entity("person:mira", "Mira", kind="person", aliases=["Mi"], attrs={"team": "core"}))
    lives_in = RelationSpec("lives_in", "state")
    met = RelationSpec("met", "event", half_life_days=30)
    store.declare_relation(met)
    store.declare_relation(lives_in)
    assert store.relations() == [lives_in, met]

    [reference] = store.put_turns("standup", [Turn("user", "I moved to Quillhaven.")]).references
    first = Observation("person:mira", "lives_in", ValueObject("Port Ellery"), at=MARCH, weight=2)
    second = Observation(
        "person:mira", "lives_in", EntityObject("city:quillhaven"), at=MARCH + DAY, source=ItemOrigin(reference)
    )
    observed = store.observe([first, second])
    assert observed == Observed(added=2, unchanged=0, entities_created=["city:quillhaven"], redacted=0)
    assert store.observe([first]).unchanged == 1

    history = store.history("person:mira", "lives_in")
    assert history[0].edge.valid_to == MARCH + DAY
    assert [entry.observations for entry in history] == [[first], [second]]

    assert store.neighbors("person:mira") == [
        Edge(
            subject="person:mira",
            subject_name="Mira",
            relation="lives_in",
            object=EntityObject("city:quillhaven"),
            object_name="city:quillhaven",
            count=1,
            weight=1,
            valid_from=MARCH + DAY,
            last_seen=MARCH + DAY,
            valid_to=None,
        )
    ]
    [before] = store.neighbors("person:mira", NeighborQuery(relation="lives_in", at=MARCH, limit=1))
    assert before.object == ValueObject("Port Ellery")
    assert store.neighbors("person:mira", NeighborQuery(relation="met")) == []

    item = store.open_item("entity:person:mira")
    assert isinstance(item, EntityItem)
    assert item.entity == store.entity("person:mira") and len(item.edges) == 1

    [entry] = store.history("person:mira", "lives_in")[1:]
    assert store.delete_observation(entry.observations[0]).observations == 1
    with pytest.raises(memoryd.NotFoundError) as raised:
        store.delete_observation(entry.observations[0])
    error = raised.value
    assert (error.kind, error.subject, error.relation) == ("observation", "person:mira", "lives_in")

    store.observe([Observation("person:mira", "met", ValueObject("Otto"), source=SourceOrigin("standup"))])
    assert store.delete_source("standup").observations == 1


def test_entities_are_found_linked_merged_and_deleted(store: Store) -> None:
    store.put_entity(Entity("person:mira", "Mira", attrs={"team": "core"}))
    store.put_entity(Entity("person:mv", "Mira Vance", kind="person"))
    assert [entity.id for entity in store.find_entities("van", 5)] == ["person:mv"]
    assert len(store.find_entities("mira", limit=1)) == 1
    assert [entity.id for entity in store.entities(None, 1)] == ["person:mira"]
    assert [entity.id for entity in store.entities("person:mira", 1)] == ["person:mv"]
    assert store.entities("person:mv", 1) == []

    text = "🐦 Mira Vance called."
    [mention] = [mention for mention in store.link(text) if mention.entity == "person:mv"]
    assert text[mention.start : mention.end] == mention.text == mention.name == "Mira Vance"

    store.merge("person:mira", "person:mv")
    assert store.entity("person:mv") == EntityInfo(
        id="person:mira",
        kind="person",
        name="Mira",
        aliases=["Mira Vance"],
        attrs={"team": "core"},
        merged=["person:mv"],
    )
    store.unmerge("person:mv")
    assert store.entity("person:mv").name == "Mira Vance"
    assert store.delete_entity("person:mv").entities == 1


def test_an_export_can_be_imported(store: Store, tmp_path: Path) -> None:
    store.put_document(Document("a", "The heron nests in March.", time=MARCH))
    store.put_vectors("model", [PassageVector("doc:a#0", array("f", [1, 0]))])
    memory = io.BytesIO()
    store.export(memory)
    lines = memory.getvalue().splitlines()
    assert len(lines) > 1 and all(isinstance(json.loads(line), dict) for line in lines)

    file = tmp_path / "export.jsonl"
    with open(file, "wb", buffering=0) as raw:
        store.export(raw)
    assert file.read_bytes().splitlines()[1:] == lines[1:]
    with open(file, "rb") as source, Store.import_(tmp_path / "copy.db", source) as copy:
        assert copy.source("a") == store.source("a")
        assert copy.stats().vectors == 1


def test_a_backup_is_a_complete_copy_of_a_store_in_use(store: Store, tmp_path: Path) -> None:
    store.put_document(Document("a", "The heron nests in March."))
    path = tmp_path / "backup.db"
    store.backup(path)
    store.put_document(Document("b", "Later."))
    with pytest.raises(memoryd.TransferError):
        store.backup(str(path))
    with Store.open(path) as copy:
        assert copy.stats().documents == 1
    assert store.purge() is True


def test_passage_sizes_belong_to_the_store(store: Store) -> None:
    text = "\n\n".join(f"Paragraph {i} about herons." for i in range(20))
    assert store.stats().passage_sizes == PassageSizes() == Tuning().passages
    before = store.put_document(Document("a", text))
    sizes = PassageSizes(tail=10, target_min=20, target_max=60, max=100)
    store.set_passage_sizes(sizes)
    assert store.stats().passage_sizes == sizes
    assert len(store.put_document(Document("b", text)).references) > len(before.references)
    with pytest.raises(memoryd.InvalidInputError):
        store.set_passage_sizes(PassageSizes(max=1))


def test_a_call_without_a_result_returns_none(store: Store) -> None:
    calls: list[Callable[[], object]] = [
        lambda: store.put_entity(Entity("a", "Mira")),
        lambda: store.set_languages(["en"]),
        store.close,
    ]
    assert [call() for call in calls] == [None, None, None]


def test_stats_and_languages(store: Store) -> None:
    store.put_document(Document("a", "Die Rechnungen sind bezahlt."))
    stats = store.stats()
    assert (stats.documents, stats.conversations, stats.turns, stats.passages) == (1, 0, 0, 1)
    assert (stats.entities, stats.observations, stats.edges) == (0, 0, 0)
    assert stats.languages == ["auto"] and stats.detected == [DetectedLanguage(language="de", passages=1)]
    assert stats.file_bytes > 0 and stats.schema_version > 0
    store.set_languages(["de", "en"])
    assert store.stats().languages == ["de", "en"]
    assert len(store.search(Query("Rechnung"))) == 1
    with pytest.raises(memoryd.InvalidInputError):
        store.set_languages(["auto", "de"])


def test_a_question_in_several_phrasings(store: Store) -> None:
    store.put_document(Document("dentist", "The check-up at the dentist was moved to September."))
    store.put_document(Document("miete", "Die Miete wird am Dritten abgebucht."))
    text = "Wann muss ich zum Zahnarzt?"
    assert store.search(text) == []
    [hit] = store.search(Query(text, phrasings=["When is the dentist appointment?"]))
    assert (hit.source, hit.phrasing) == ("dentist", 1)
    assert store.search("Miete")[0].phrasing is None

    vector = array("f", [1, 0])
    store.put_vectors("toy", [PassageVector("doc:miete#0", vector)])
    [near] = store.search(Query("alquiler", phrasings=["rent", Phrasing("lease", vector=vector)], limit=1))
    assert (near.source, near.phrasing, near.scores.similarity) == ("miete", 2, 1.0)
    assert "Miete" in store.render([near]).text
    with pytest.raises(memoryd.InvalidInputError):
        store.search(Query("x", phrasings=["y"] * (Query.MAX_PHRASINGS + 1)))


def test_the_stub_describes_the_extension() -> None:
    stub = Path(memoryd.__file__).with_name("_native.pyi")
    body = ast.parse(stub.read_text(encoding="utf-8")).body
    described = {node.name: node for node in body if isinstance(node, ast.ClassDef)}
    assert described.keys() == {name for name, value in vars(memoryd._native).items() if isinstance(value, type)}
    for name, node in described.items():
        extension = getattr(memoryd, name)
        assert ast.get_docstring(node) == extension.__doc__
        methods = {node.name: node for node in node.body if isinstance(node, ast.FunctionDef)}
        public = {name for name in vars(extension) if not name.startswith("_")}
        assert public == {name for name in methods if not name.startswith("_")}
        for name in public:
            assert ast.get_docstring(methods[name]) == getattr(extension, name).__doc__, name
