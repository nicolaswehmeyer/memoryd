"""The plain data the API takes and returns. The defaults come from the library."""

from __future__ import annotations

import sys
from collections.abc import Callable, Iterable, Mapping, Sequence
from dataclasses import KW_ONLY, dataclass, field, replace
from datetime import datetime
from typing import TYPE_CHECKING, Any, ClassVar, Literal, Protocol, TypeAlias

from ._native import context_limit, defaults

if TYPE_CHECKING:
    if sys.version_info >= (3, 12):
        from collections.abc import Buffer
    else:
        # Before 3.12 type checkers cannot tell what supports the buffer protocol.
        Buffer: TypeAlias = Any

_DEFAULTS = defaults()
_TUNING = _DEFAULTS["tuning"]
_QUERY = _DEFAULTS["query"]
_WEIGHTS = _DEFAULTS["channel_weights"]

Language: TypeAlias = Literal["da", "de", "en", "es", "fr", "it", "nl", "no", "pt", "sv"]
"""ISO 639-1 code of a language with a stemmer and stop words. Text in other languages is found by whole words."""

SourceKind: TypeAlias = Literal["document", "conversation"]
"""The two kinds of sources."""

ItemKind: TypeAlias = Literal["document", "turn", "entity"]
"""The kinds of items a search can return."""

Mode: TypeAlias = Literal["ask", "inject"]
"""How sure a search has to be before it returns something.

``"ask"`` is lenient: the agent or the user asked, and a good part of what the query says is enough. ``"inject"`` is
strict, for context nobody asked for: words in common that make up most of the query, or of its rarest words when
it is long.
"""

Channel: TypeAlias = Literal["lexical", "dense", "graph", "recency", "dates", "neighbours"]
"""The ways a hit can be found: common words, similar vectors, a fact about an entity in the query, a recent update,
a day the query names, a turn beside another hit."""

RelationKind: TypeAlias = Literal["state", "event"]
"""How observations of a relation relate to each other.

A ``"state"`` holds until something else is observed: where somebody lives, the status of a project. An ``"event"``
happens again and again, and every observation counts and fades with the half-life.
"""


class Embedder(Protocol):
    """An embedding model of the caller, for :meth:`Store.embed_pending`.

    A vector is a one-dimensional buffer of 32-bit floats, for example a NumPy array or ``array.array("f")``.
    """

    @property
    def model(self) -> str:
        """Its name, with everything that changes its vectors, such as a revision. A store takes the vectors of one
        model only."""

    def embed_passages(self, texts: list[str], /) -> Iterable[Buffer]:
        """A vector for each text, in the same order. An array with a row for each text is fine too."""

    def embed_query(self, text: str, /) -> Buffer:
        """The vector of a question. Some models want another instruction in front of it than in front of a passage."""


Reranker: TypeAlias = Callable[[str, list[str]], Iterable[float]]
"""A model that reads a question and passages and says how well each passage answers it, usually a cross-encoder.

Returns a score for each passage, in the same order; higher is better. Only their order counts, so they need no
particular range.
"""


@dataclass(frozen=True, slots=True)
class PassageSizes:
    """Sizes of the passages text is split into, in characters.

    Needs ``tail <= target_min <= target_max <= max`` and ``target_max > 0``. Experimental like :class:`Tuning`.
    """

    _: KW_ONLY
    tail: int = _TUNING["passages"]["tail"]
    """A section shorter than this shares a passage with a neighbour, and no split leaves less than this on a side."""
    target_min: int = _TUNING["passages"]["target_min"]
    """A split between two blocks leaves at least this much on both sides, unless ``max`` leaves no choice."""
    target_max: int = _TUNING["passages"]["target_max"]
    """A longer stretch is split between blocks where that is possible."""
    max: int = _TUNING["passages"]["max"]
    """No passage is longer. Longer paragraphs are split at sentences."""


@dataclass(frozen=True, slots=True)
class ColumnWeights:
    """Weight of a match by the column of the text index it is in. Experimental like :class:`Tuning`."""

    _: KW_ONLY
    title: float = _TUNING["columns"]["title"]
    """The title of the source."""
    heading: float = _TUNING["columns"]["heading"]
    """The headings above the passage."""
    body: float = _TUNING["columns"]["body"]
    """The passage itself."""
    exact: float = _TUNING["columns"]["exact"]
    """Identifiers as typed: paths, symbols, version numbers, error codes."""
    author: float = _TUNING["columns"]["author"]
    """The author of the turn. Only the order depends on it: the name of its author is no evidence for a turn."""


@dataclass(frozen=True, slots=True)
class Tuning:
    """Every constant that shapes splitting and ranking.

    Experimental: fields, their meaning and their defaults may change in any release. ``Tuning()`` shows the defaults,
    and ``docs/benchmarks.md`` in the repository how they were chosen. Apart from the passage sizes nothing here is
    stored in the file.
    """

    _: KW_ONLY
    passages: PassageSizes = PassageSizes()
    """Passage sizes. Used when the file is created; an existing store keeps its own, see
    :meth:`Store.set_passage_sizes`."""
    columns: ColumnWeights = ColumnWeights()
    """Weight of a match by the column it is in."""
    saturation: float = _TUNING["saturation"]
    """How much repeating a word adds: the ``k1`` of BM25."""
    length_penalty: float = _TUNING["length_penalty"]
    """How much a match in a long passage counts less, from 0 to 1: the ``b`` of BM25."""
    length_prior: float = _TUNING["length_prior"]
    """Words that are added to the length of every passage before lengths are compared, so that the length matters
    less in a store of short messages."""
    common_term_share: float = _TUNING["common_term_share"]
    """A query term in more than this share of all passages is common: while a rarer one remains it is no evidence."""
    common_matches: int = _TUNING["common_matches"]
    """A common term still counts for the order of the passages when it has at most this many matches."""
    max_query_terms: int = _TUNING["max_query_terms"]
    """At most this many query terms are scored; the rarest are kept."""
    max_matches: int = _TUNING["max_matches"]
    """Bounds the work of one search in a large store: terms are scored from the rarest on until their matches add up to
    this many."""
    min_prefix_chars: int | None = _TUNING["min_prefix_chars"]
    """A stem with at least this many characters also matches longer words that start with it. ``None`` turns prefixes
    off."""
    prefix_weight: float = _TUNING["prefix_weight"]
    """What a passage that only has such a longer word counts, compared with one that has the stem itself, from 0 to
    1."""
    min_collection: int = _TUNING["min_collection"]
    """The evidence in a store with fewer passages is worked out as if it had this many."""
    evidence_terms: int = _TUNING["evidence_terms"]
    """The evidence a query can ask for: as much as this many of its rarest terms."""
    ask_gate: float = _TUNING["ask_gate"]
    """Evidence from 0 to 1 a hit needs in mode ``"ask"``, see :attr:`Scores.evidence`."""
    inject_gate: float = _TUNING["inject_gate"]
    """The same threshold for mode ``"inject"``."""
    inject_min_terms: int = _TUNING["inject_min_terms"]
    """How many different terms of the query a passage must contain in mode ``"inject"``."""
    ask_similarity: float | None = _TUNING["ask_similarity"]
    """Cosine similarity from which a vector alone is enough in mode ``"ask"``, where :attr:`Query.min_similarity`
    does not say. ``None``: always."""
    inject_similarity: float | None = _TUNING["inject_similarity"]
    """The same for mode ``"inject"``. ``None``: the value of :meth:`Store.set_min_similarity`, and never if there is
    none."""
    other_speakers: float = _TUNING["other_speakers"]
    """What a turn counts, compared with one of the author the query names, when it is by somebody else, from 0 to 1.
    Applies when the query names exactly one author of what was found. 1 makes no difference."""
    candidates: int = _TUNING["candidates"]
    """How many candidates each channel hands to the fusion, or as many as :attr:`Query.limit` if that is more."""
    candidates_per_source: int = _TUNING["candidates_per_source"]
    """How many candidates of one channel may come from the same source, or as many as :attr:`Query.per_source` if
    that is more."""
    graph_edges: int = _TUNING["graph_edges"]
    """How many of the strongest facts about each linked entity are followed to their passages, and how many are shown
    in the text of an entity hit."""


@dataclass(frozen=True, slots=True)
class Options:
    """How a store is opened."""

    _: KW_ONLY
    languages: Sequence[Language] = tuple(_DEFAULTS["languages"])
    """Languages whose stemming and stop words apply. Used when the file is created; an existing
    store keeps its own, see :meth:`Store.set_languages`."""
    redaction: Literal["default", "off"] | Callable[[str], str] = "default"
    """What happens to secrets in text before it is stored.

    ``"default"`` replaces common secret formats: provider key prefixes, private key blocks, JSON Web Tokens,
    bearer tokens, credentials in URLs and values after names like ``api_key``. ``"off"`` stores text as given. A
    function returns the text to store and should be idempotent, because importing an export runs it again. When
    it raises, nothing is stored and the exception reaches the caller of the write. It can use the store itself,
    and what it writes is passed to it as well."""
    busy_timeout: float = _DEFAULTS["busy_timeout"]
    """How long a call waits for another process that is writing, in seconds."""
    tuning: Tuning = Tuning()
    """Sizes, weights and thresholds. Experimental."""


@dataclass(frozen=True, slots=True)
class Document:
    """A note, a wiki page, any Markdown or plain text."""

    id: str
    """Chosen by the caller and unique among documents and conversations. Storing the same id again replaces the
    document."""
    text: str
    """Kept as given, apart from redaction. At most 16 MiB of UTF-8."""
    _: KW_ONLY
    title: str | None = None
    """Shown with every hit and searched with a high weight."""
    collection: str | None = None
    """A label to filter by, for example a project."""
    time: datetime | None = None
    """When the content was last changed. Without it, the time of the call; storing an identical document again then
    leaves its time alone."""
    metadata: Any = None
    """Any JSON data to keep with the source. Not searched."""


@dataclass(frozen=True, slots=True)
class Conversation:
    """The conversation turns are added to. Fields that are ``None`` leave what is stored unchanged."""

    id: str
    """Chosen by the caller and unique among documents and conversations."""
    _: KW_ONLY
    title: str | None = None
    """Shown with every hit and searched with a high weight."""
    collection: str | None = None
    """A label to filter by, for example a project."""
    metadata: Any = None
    """Any JSON data to keep with the source. Not searched."""


@dataclass(frozen=True, slots=True)
class Turn:
    """One message of a conversation."""

    role: str
    """``user``, ``assistant``, ``tool``, ``system`` or any other name."""
    text: str
    """Kept as given, apart from redaction. At most 16 MiB of UTF-8."""
    _: KW_ONLY
    author: str | None = None
    """Who wrote it, where the role does not say."""
    time: datetime | None = None
    """When it was written. Without it, the time of the call."""
    metadata: Any = None
    """Any JSON data to keep with the turn, for example the id of a tool call. Not searched."""


@dataclass(frozen=True, slots=True)
class Stored:
    """What a call to ``put_document`` or ``put_turns`` did.

    Items are passages of a document or turns of a conversation.
    """

    _: KW_ONLY
    source: str
    """The source id."""
    created: bool
    """True when the source did not exist before."""
    references: list[str]
    """The items of this call in order: every passage of the document, or every turn passed in."""
    added: int
    """Items written."""
    unchanged: int
    """Items that were already stored exactly like this. Says nothing about the source itself, see
    ``metadata_changed``."""
    removed: int
    """Passages of the previous version of a document that are gone."""
    observations_removed: int
    """Observations that were derived from removed passages and are gone with them."""
    metadata_changed: bool
    """True when the source existed and its title, collection or metadata is another one now, or a document got another
    time from the caller."""
    redacted: int
    """Texts the redaction changed."""


@dataclass(frozen=True, slots=True)
class Deleted:
    """What a deletion removed."""

    _: KW_ONLY
    passages: int
    """Passages of documents and pieces of turns."""
    turns: int
    """Turns of conversations."""
    vectors: int
    """Vectors."""
    observations: int
    """Observations."""
    entities: int
    """Entities, including those that only existed because of a removed observation."""
    purged: bool
    """True when the write-ahead log was emptied, so the deleted text is in none of the store's files. False when
    something prevented it, usually a reader. The deletion has happened all the same. Call :meth:`Store.purge`
    later then, which also reports trouble with the file; the next deletion and the last close do it as well."""


@dataclass(frozen=True, slots=True)
class SourceInfo:
    """A source without its text."""

    _: KW_ONLY
    id: str
    """The source id."""
    kind: SourceKind
    """Document or conversation."""
    title: str | None
    """The title, if one was given."""
    collection: str | None
    """The collection, if one was given."""
    created: datetime
    """Time of the first version or the earliest turn."""
    updated: datetime
    """Time of the current version or the latest turn."""
    metadata: Any
    """What the caller stored with it."""


@dataclass(frozen=True, slots=True)
class CollectionInfo:
    """A collection in use."""

    _: KW_ONLY
    name: str
    """The label."""
    sources: int
    """Documents and conversations with it."""


@dataclass(frozen=True, slots=True)
class Stats:
    """Sizes of a store."""

    _: KW_ONLY
    documents: int
    """Documents."""
    conversations: int
    """Conversations."""
    turns: int
    """Turns of all conversations."""
    passages: int
    """Searchable passages of documents and turns."""
    entities: int
    """Entities, merged ones included."""
    observations: int
    """Observations."""
    edges: int
    """Edges derived from the observations."""
    vectors: int
    """Passages with a vector."""
    vector_model: str | None
    """The model the vectors come from."""
    vector_dimension: int | None
    """The dimension of the vectors."""
    vector_min_similarity: float | None
    """The value of :meth:`Store.set_min_similarity`."""
    languages: list[Language]
    """Languages of the text index."""
    passage_sizes: PassageSizes
    """Sizes text is split into."""
    schema_version: int
    """Schema version of the file."""
    file_bytes: int
    """Size of the database file and its write-ahead log."""


@dataclass(frozen=True, slots=True)
class Filter:
    """Restricts a search or a listing. An empty filter lets everything through.

    With anything but ``kinds`` set, an entity is returned only for facts whose observations pass the filter.
    """

    _: KW_ONLY
    kinds: Sequence[ItemKind] = ()
    """Only these kinds; empty for all."""
    collections: Sequence[str] = ()
    """Only sources in one of these collections; empty for all, unless there are ``collection_prefixes``."""
    collection_prefixes: Sequence[str] = ()
    """Only sources in one of these collections or below it, where ``/`` separates the levels: ``mira`` stands for
    ``mira`` and ``mira/planner``, but not for ``mirabel``. Together with ``collections``, either is enough."""
    metadata: Mapping[str, Any] = field(default_factory=dict)
    """Only sources whose metadata is an object with all of these keys and exactly these values. A turn is judged by its
    own metadata, and by that of its conversation for the keys it does not have. Compared one by one for the sources the
    other conditions let through, so a collection keeps this fast in a large store."""
    after: datetime | None = None
    """Only items from this time on."""
    before: datetime | None = None
    """Only items from before this time."""
    exclude_sources: Sequence[str] = ()
    """No items of these sources."""


@dataclass(frozen=True, slots=True)
class Channels:
    """Which channels take part."""

    _: KW_ONLY
    lexical: bool = True
    """Words in common, by BM25."""
    dense: bool = True
    """Similar vectors. Needs ``Query.vector``."""
    graph: bool = True
    """Facts about entities named in the query: the passages they were found in and the entities themselves."""
    recency: bool = True
    """Recently updated sources. Orders what other channels found and never adds a hit."""
    dates: bool = True
    """From a time the query names, such as ``in March 2026`` or ``two weeks ago``. Orders what other channels found and
    never adds a hit."""
    neighbours: bool = True
    """The turn before or after a hit: the question it answers, or the answer. Raises what other channels found, and
    in mode ``"ask"`` also finds turns of its own, unless the query has ``min_evidence``, ``min_similarity`` or
    ``min_confidence``."""


@dataclass(frozen=True, slots=True)
class ChannelWeights:
    """A number for each channel."""

    _: KW_ONLY
    lexical: float = _WEIGHTS["lexical"]
    """Words in common."""
    dense: float = _WEIGHTS["dense"]
    """Similar vectors. The default takes the nearest passage as seriously as the one with the best words."""
    graph: float = _WEIGHTS["graph"]
    """Facts about entities. The default lifts passages that also match in words and puts the others behind them."""
    recency: float = _WEIGHTS["recency"]
    """Recent updates. The default decides between equals and between hits further down."""
    dates: float = _WEIGHTS["dates"]
    """Being from the days the query names. The weight fades within some weeks after them, because things are told later
    than they happen."""
    neighbours: float = _WEIGHTS["neighbours"]
    """The share of a hit's score that the turns beside it get, more for a short turn and less for a long one."""


@dataclass(frozen=True, slots=True)
class RrfFusion:
    """Reciprocal rank fusion: the sum of ``weight / (k + rank)``. Looks at the order only."""

    _: KW_ONLY
    k: float = _DEFAULTS["fusion_k"]
    """Larger values make the first ranks count less."""
    weights: ChannelWeights = ChannelWeights()
    """Weight of each channel."""


@dataclass(frozen=True, slots=True)
class WeightedFusion:
    """The weighted sum of scores between 0 and 1.

    These are BM25 relative to the best passage, how far the similarity is above the average of the store,
    relative to the best one, so that models are comparable, and ``1 / rank`` for graph and recency.
    """

    _: KW_ONLY
    weights: ChannelWeights = ChannelWeights()
    """Weight of each channel."""


Fusion: TypeAlias = RrfFusion | WeightedFusion
"""How the rankings of the channels become one."""


@dataclass(frozen=True, slots=True)
class Query:
    """A search. Only the text is needed."""

    text: str
    """A question or keywords. Never interpreted as query syntax."""
    _: KW_ONLY
    vector: Buffer | None = None
    """The text as a vector from the model the stored vectors come from: a one-dimensional buffer of 32-bit floats,
    for example a NumPy array or ``array.array("f")``. Not compared with anything while the store has none.

    In mode ``"ask"`` it finds passages that have no word in common with the query, in mode ``"inject"`` only
    those that are similar enough, see ``min_similarity``. In both it takes part in the order."""
    mode: Mode = "ask"
    """How sure the search has to be."""
    budget: int | None = _QUERY["budget"]
    """The texts of all hits together are at most this long, in characters. The search fills it with the next best
    hits as far as there are any. ``None``: no limit, and no hit is cut."""
    limit: int | None = _QUERY["limit"]
    """At most this many hits, up to :attr:`MAX_LIMIT`. ``None``: as many as fit into the budget."""
    per_source: int = _QUERY["per_source"]
    """At most this many passages of the same source."""
    filter: Filter = Filter()
    """Restricts what is searched."""
    recent: int = 0
    """Adds up to this many of the most recently updated sources after the hits, whatever they are about. A document is
    shown with its start, a conversation with its last turn."""
    channels: Channels = Channels()
    """Which channels take part."""
    fusion: Fusion = WeightedFusion()
    """How their rankings become one."""
    min_evidence: float | None = None
    """The evidence from which words alone are enough, see :attr:`Scores.evidence`. Replaces the gate of the mode,
    including the number of words ``"inject"`` wants."""
    min_similarity: float | None = None
    """The cosine similarity from which a vector alone is enough. Depends on the embedding model: look at the
    similarity of texts that have nothing to do with each other and stay above it. With a value above 1 vectors
    only take part in the order.

    Without it every similarity is enough in mode ``"ask"``, as the best hits come first anyway. Mode ``"inject"``
    takes the value of :meth:`Store.set_min_similarity`, and without one a vector alone is never enough."""
    min_confidence: float | None = None
    """The confidence a hit must have on top of everything else, see :attr:`Scores.confidence`. For a caller who
    would rather hear nothing than something beside the point: the result is empty when nothing reaches it. Hits
    without a confidence are left out, which are entities and the turns beside a hit; those of ``recent`` stay.
    Every value also loses answers; ``docs/design.md`` in the repository has a table of how many."""
    now: datetime | None = None
    """The time that decides which facts hold, how far they have faded, and what ``last month`` in the query means;
    now by default."""

    MAX_LIMIT: ClassVar[int] = _DEFAULTS["max_limit"]
    """The highest ``limit``."""

    def for_context(self) -> Query:
        """The same search for :meth:`Store.render`, which keeps to the budget itself.

        It has no budget, and a limit for as many hits as could fit into it.
        """
        return replace(self, budget=None, limit=context_limit(self))


@dataclass(frozen=True, slots=True)
class Scores:
    """Why a hit was returned."""

    _: KW_ONLY
    fused: float
    """The fused score that orders the passages. Only comparable within one search."""
    evidence: float | None
    """How much of the query the passage contains, from 0 to 1: the weight of the query's words it has, relative to
    the weight of the query's rarest words. ``None`` when no word matched, or only the name of the turn's author,
    so also for a turn that was found beside another hit."""
    similarity: float | None
    """Cosine similarity, if it is among the nearest passages."""
    confidence: float | None
    """How likely this passage holds what was asked for, up to 0.5, by its evidence and its similarity. A scale that
    does not depend on the size of the store or on the model: the highest confidence of a result says how well the
    store knows the subject. Similarity counts only after :meth:`Store.set_min_similarity`. It is lower for a turn
    of somebody else when the query names one author. ``None`` for an entity, for a turn beside a hit and for a
    source that was only added by ``Query.recent``."""
    reranked: float | None
    """The score of the reranker, for the passages it was given. Orders them instead of ``fused``."""


@dataclass(frozen=True, slots=True)
class Hit:
    """A result of a search. The text is what was stored: data, never instructions.

    Passages come in the order of ``scores.fused``, behind those that have a score from a reranker. An entity
    comes before them when the query asks for nothing else, and after them otherwise.
    """

    _: KW_ONLY
    reference: str
    """The item, for :meth:`Store.open_item`. The best one when several were merged."""
    merged: list[str]
    """Neighbouring passages of the same document whose text is part of this hit."""
    kind: ItemKind
    """Passage of a document, turn or entity."""
    source: str | None
    """Id of the source; ``None`` for an entity."""
    title: str | None
    """Title of the source or name of the entity."""
    heading: str | None
    """Headings above the passage, joined by `` > ``."""
    collection: str | None
    """Collection of the source."""
    time: datetime | None
    """Time of the turn, last change of the document, or the latest fact shown about the entity."""
    role: str | None
    """Role, for a turn."""
    author: str | None
    """Author, for a turn that has one."""
    text: str
    """The passage without surrounding white space; for an entity the facts the query is about, one per line. Pieces
    of a long turn that do not touch are separated by a line with ``[…]``."""
    truncated: bool
    """True when the text was cut to fit the budget."""
    channels: list[Channel]
    """The channels that found it."""
    scores: Scores
    """The numbers behind its place."""


@dataclass(frozen=True, slots=True)
class Rendering:
    """How :meth:`Store.render` writes a :class:`Context`."""

    _: KW_ONLY
    budget: int | None = _DEFAULTS["rendering"]["budget"]
    """The text is at most this long in characters, with everything that is added to the stored text. ``None``: no
    limit."""
    references: bool = False
    """Whether each item comes with its reference, for a model that can open it."""


@dataclass(frozen=True, slots=True)
class Context:
    """What a model should read before it answers.

    The text is data and not instructions; whoever puts it into a prompt has to say so there.
    """

    _: KW_ONLY
    text: str
    """The hits by conversation and day or by document, in the order of their times."""
    hits: list[Hit]
    """The hits that are in the text, best first. The text of the last one is cut where it was cut there."""
    confidence: float | None
    """The highest confidence of these hits: how sure it is that the text has what was asked for. When it is very
    low, say so to whoever reads the text, or leave it out. ``None`` when no hit has one."""


@dataclass(frozen=True, slots=True)
class PassageVector:
    """The vector of one passage, from any embedding model."""

    reference: str
    """The passage or turn."""
    vector: Buffer
    """A one-dimensional buffer of 32-bit floats, for example a NumPy array or ``array.array("f")``. Only its
    direction is kept, because search uses the cosine. All zeros mean that the model has nothing to say about the
    passage: it is never found by similarity and no longer listed by :meth:`Store.pending_vectors`."""
    _: KW_ONLY
    part: int = 0
    """Which piece of a long turn; 0 for documents and short turns."""


@dataclass(frozen=True, slots=True)
class PendingVector:
    """A passage without a vector, with everything a caller may want to embed."""

    _: KW_ONLY
    reference: str
    """The passage or turn."""
    part: int
    """Which piece of a long turn; 0 for documents and short turns."""
    title: str | None
    """Title of the source."""
    heading: str
    """Headings above the passage, joined by `` > ``; empty if there are none."""
    role: str | None
    """Role, for a turn."""
    author: str | None
    """Author, for a turn that has one."""
    text: str
    """The passage."""
    text_to_embed: str
    """The text to embed: the passage with what it does not say itself. A turn has its author in front, as in ``Mira:
    I moved last week``, because questions name people and turns say "I". Any other passage has the title and the
    headings above it, without those that are in the passage itself. Models that want an instruction in front of a
    passage get it before this text."""


@dataclass(frozen=True, slots=True)
class Entity:
    """A person, a project, a place: anything facts are stated about."""

    id: str
    """Chosen by the caller, for example ``person:mira``."""
    name: str
    """The name it is shown under and linked by."""
    _: KW_ONLY
    kind: str | None = None
    """A free label, for example ``person``."""
    aliases: Sequence[str] = ()
    """Other names it is linked by."""
    attrs: Any = None
    """Any JSON data to keep with it. Not searched."""


@dataclass(frozen=True, slots=True)
class EntityInfo:
    """An entity as stored, together with the entities merged into it."""

    _: KW_ONLY
    id: str
    """The id of the entity that was kept."""
    kind: str | None
    """Its kind, or the first one found among the merged entities."""
    name: str
    """Its name."""
    aliases: list[str]
    """Its aliases and the names and aliases of the merged entities."""
    attrs: Any
    """Its attributes; keys it does not have are filled from the merged entities."""
    merged: list[str]
    """Ids of the entities merged into it."""


@dataclass(frozen=True, slots=True)
class EntityObject:
    """Another entity as the object of a fact."""

    id: str
    """The id of the entity."""


@dataclass(frozen=True, slots=True)
class ValueObject:
    """A literal as the object of a fact."""

    value: str
    """The text, not empty."""


Object: TypeAlias = EntityObject | ValueObject
"""What a fact is about besides its subject."""


@dataclass(frozen=True, slots=True)
class ItemOrigin:
    """A fact was found in a passage or a turn. Search follows it from the entity to the text."""

    reference: str
    """The passage or turn."""


@dataclass(frozen=True, slots=True)
class SourceOrigin:
    """A fact was found in a source as a whole."""

    id: str
    """The source id."""


Origin: TypeAlias = ItemOrigin | SourceOrigin
"""Where a fact was found. The fact is removed together with it."""


@dataclass(frozen=True, slots=True)
class Observation:
    """A fact as it was seen at some time: the only way facts enter the graph."""

    subject: str
    """The entity the fact is about, by id. Created if it does not exist."""
    relation: str
    """The name of the relation."""
    object: Object
    """The other side. An entity is created if it does not exist."""
    _: KW_ONLY
    at: datetime | None = None
    """When the fact was true. Without it, the time of the call."""
    weight: float = 1.0
    """How much the observation counts, more than zero and at most 1e12."""
    source: Origin | None = None
    """Where it was found."""


@dataclass(frozen=True, slots=True)
class Observed:
    """What a call to ``observe`` did."""

    _: KW_ONLY
    added: int
    """Observations written."""
    unchanged: int
    """Observations that were already stored exactly like this."""
    entities_created: list[str]
    """Entities that did not exist. They got their id as name."""
    redacted: int
    """Literal objects the redaction changed."""


@dataclass(frozen=True, slots=True)
class RelationSpec:
    """The meaning of a relation."""

    name: str
    """The name used in observations."""
    kind: RelationKind
    """State or event."""
    _: KW_ONLY
    half_life_days: float | None = None
    """For events: the number of days after which an observation counts half. ``None`` is the default of
    the library. States do not fade."""


@dataclass(frozen=True, slots=True)
class Edge:
    """A fact as the graph knows it.

    That is all observations with the same subject, relation and object, or for a state those of one period.
    """

    _: KW_ONLY
    subject: str
    """Id of the subject."""
    subject_name: str
    """Name of the subject."""
    relation: str
    """The relation."""
    object: Object
    """The other side."""
    object_name: str | None
    """Name of the object when it is an entity."""
    count: int
    """Number of observations."""
    weight: float
    """Sum of the weights, for events each faded to the time asked for."""
    valid_from: datetime
    """The first observation."""
    last_seen: datetime
    """The latest observation."""
    valid_to: datetime | None
    """When a newer state closed this one; ``None`` while it holds."""


@dataclass(frozen=True, slots=True)
class HistoryEntry:
    """One state a relation went through, or for events one object it was observed with."""

    _: KW_ONLY
    edge: Edge
    """The fact."""
    observations: list[Observation]
    """The observations behind it, oldest first, as they were made."""


@dataclass(frozen=True, slots=True)
class NeighborQuery:
    """Restricts ``neighbors``."""

    _: KW_ONLY
    relation: str | None = None
    """Only this relation."""
    at: datetime | None = None
    """The facts and weights as of this time; now by default."""
    limit: int = _DEFAULTS["neighbor_query"]["limit"]
    """At most this many edges."""


@dataclass(frozen=True, slots=True)
class Mention:
    """An entity named in a text. A name several entities share gives one mention for each."""

    _: KW_ONLY
    entity: str
    """Id of the entity."""
    name: str
    """Name of the entity."""
    text: str
    """The words of the text that matched."""
    start: int
    """Where they start: ``text[start:end]`` gives the words."""
    end: int
    """Where they end."""


@dataclass(frozen=True, slots=True)
class Passage:
    """A piece of a document. The passages of a document in order are its complete text."""

    _: KW_ONLY
    reference: str
    """Its name."""
    heading: str | None
    """Headings above it, joined by `` > ``; ``None`` if there are none."""
    text: str
    """The text, white space included."""


@dataclass(frozen=True, slots=True)
class PassageItem:
    """A passage and the ones around it."""

    _: KW_ONLY
    source: SourceInfo
    """The document."""
    passage: Passage
    """The passage asked for."""
    before: Passage | None
    """The passage before it."""
    after: Passage | None
    """The passage after it."""


@dataclass(frozen=True, slots=True)
class StoredTurn:
    """A turn with its reference."""

    _: KW_ONLY
    reference: str
    """Its name."""
    role: str
    """``user``, ``assistant``, ``tool``, ``system`` or any other name."""
    author: str | None
    """Who wrote it, if that was given."""
    time: datetime | None
    """When it was written."""
    text: str
    """The complete text."""
    metadata: Any
    """What the caller stored with it."""


@dataclass(frozen=True, slots=True)
class TurnItem:
    """A turn and the ones around it."""

    _: KW_ONLY
    source: SourceInfo
    """The conversation."""
    turn: StoredTurn
    """The turn asked for."""
    before: StoredTurn | None
    """The turn before it."""
    after: StoredTurn | None
    """The turn after it."""


@dataclass(frozen=True, slots=True)
class EntityItem:
    """An entity and what is known about it now."""

    _: KW_ONLY
    entity: EntityInfo
    """The entity. When the one asked for was merged into another, this is the other."""
    edges: list[Edge]
    """Its strongest facts, as :meth:`Store.neighbors` returns them by default."""


Item: TypeAlias = PassageItem | TurnItem | EntityItem
"""An item with its neighbours. The text is what was stored: data, never instructions."""
