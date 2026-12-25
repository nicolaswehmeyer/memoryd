# Python API

The package `memoryd` mirrors the Rust library: the same methods, options and types. Everything is typed and documented
in the package, so an editor or `help(memoryd.Store)` shows this reference too. Installation and a quickstart are in
[bindings/python](../bindings/python/README.md).

## Conventions

- **Arguments and results** are frozen dataclasses. They compare by value, have a readable `repr`, work with
  `dataclasses.asdict` and `match`, and can be pickled. A default written as `...` below comes from the library:
  `print(memoryd.Options())` or `print(memoryd.Query(""))` shows it, and [benchmarks.md](benchmarks.md) has how those
  for ranking were chosen.
- **Threads.** A `Store` can be shared between threads. Other Python threads run while a call works, reads run side by
  side and writes wait for each other.
- **asyncio.** All calls block. In a coroutine use `await asyncio.to_thread(store.search, query)`.
- **Times** are `datetime` objects. Arguments need a time zone, results are in UTC with millisecond precision. An
  argument without a time zone is refused instead of guessed.
- **References** are strings: `doc:<source>#<n>`, `turn:<source>#<n>`, `entity:<id>`.
- **Vectors** are one-dimensional buffers of 32-bit floats: a NumPy array with `dtype=numpy.float32`,
  `array.array("f")`, a `memoryview`. They are copied once. NumPy is not required, and a list or an array of 64-bit
  floats is a `TypeError`.
- **JSON data** (`metadata`, `attrs`) is what the module `json` can write.
- **Sizes** such as `budget` count characters, like `len`.
- Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to label
  it as such.

## Opening and closing

| Method | Result | |
|---|---|---|
| `Store.open(path, options=None)` | `Store` | Opens a store, creating or upgrading the file. |
| `Store.import_(path, file, options=None)` | `Store` | Creates a store from an export, read from a binary file object. |
| `export(file)` | | Writes everything as JSON Lines to a binary file object. |
| `close()` | | Closes the store and reports what goes wrong. Waits for calls that are still running in other threads, which end with their real results. |
| `backup(path)` | | Writes a complete copy to a new file while the store is in use. Never overwrites one. |
| `purge()` | `bool` | Empties the write-ahead log after a deletion with `purged=False`. False when a reader still kept it. |
| `stats()` | `Stats` | Counts and sizes. |
| `set_languages(languages)` | | Changes the languages and builds the text index again if they differ. |
| `set_typeahead(on)` | | Builds or removes the index that mode `typeahead` needs. |
| `set_passage_sizes(sizes)` | | Changes the sizes text is split into from now on. |

`import_` ends with an underscore because `import` is a keyword. A store is a context manager:

```python
with Store.open("memory.db") as store, open("backup.jsonl", "wb") as file:
    store.export(file)
```

**Closing and your own functions.** `close`, and with it the end of a `with` block, waits for calls in other threads,
and calls can wait for an embedder, a reranker, a redaction function or a file object of yours. So that they never wait
for each other:

- Such a function gets a `CloseInCallError` when it closes the store that has called it, and the store stays open.
- **It must not wait for another thread that closes the store**, for example with `Thread.join` or `Future.result`. That
  cannot be noticed, and both wait forever.
- `close` blocks its thread. In a coroutine use `await asyncio.to_thread(store.close)`, above all when an embedder needs
  the event loop. `AsyncMemory` of the mem0 interface does this at the end of an `async with` block, and its `close()`
  raises `RuntimeError` instead of blocking a loop that its embedder needs. Close it through the memory and not through
  `memory.store`.

```python
Options(
    *,
    languages: Sequence[Language] = ...,
    redaction: Literal["default", "off"] | Callable[[str], str] = "default",
    busy_timeout: float = ...,
    embed_hints: bool = False,
    upgrade: bool = True,
    tuning: Tuning = Tuning(),
)
Tuning(
    *,
    passages: PassageSizes = PassageSizes(),
    columns: ColumnWeights = ColumnWeights(),
    saturation: float = ...,
    length_penalty: float = ...,
    length_prior: float = ...,
    common_term_share: float = ...,
    common_matches: int = ...,
    max_query_terms: int = ...,
    max_matches: int = ...,
    min_prefix_chars: int | None = ...,
    min_part_chars: int | None = ...,
    prefix_weight: float = ...,
    part_weight: float = ...,
    min_collection: int = ...,
    evidence_terms: int = ...,
    ask_gate: float = ...,
    inject_gate: float = ...,
    inject_gate_short: float = ...,
    short_passage: int = ...,
    inject_min_terms: int = ...,
    ask_similarity: float | None = ...,
    inject_similarity: float | None = ...,
    other_speakers: float = ...,
    candidates: int = ...,
    candidates_per_source: int = ...,
    graph_edges: int = ...,
)
PassageSizes(
    *,
    tail: int = ...,
    target_min: int = ...,
    target_max: int = ...,
    max: int = ...,
)
ColumnWeights(
    *,
    title: float = ...,
    heading: float = ...,
    body: float = ...,
    exact: float = ...,
    author: float = ...,
    hints: float = ...,
)
Language = Literal["auto", "da", "de", "en", "es", "fr", "it", "nl", "no", "pt", "sv"]
DetectedLanguage(*, language: Language | None, passages: int)
Stats(
    *,
    documents: int,
    conversations: int,
    turns: int,
    passages: int,
    entities: int,
    observations: int,
    edges: int,
    vectors: int,
    hints: int,
    vector_model: str | None,
    vector_dimension: int | None,
    vector_min_similarity: float | None,
    languages: list[Language],
    detected: list[DetectedLanguage],
    typeahead: bool,
    passage_sizes: PassageSizes,
    schema_version: int,
    file_bytes: int,
)
```

`languages` is `["auto"]` by default: every text is analysed in the language it is written in. `Query.phrasings` asks
the same question again in other words or languages; the best match with any of them counts.

`Tuning`, `PassageSizes` and `ColumnWeights` are experimental and can change in any release. The passage sizes belong to
the store: the option is used when the file is created, `set_passage_sizes` changes them later. `min_prefix_chars=None`
turns prefixes off, and `min_part_chars=None` the parts of compounds.

A **redaction function** gets every text before it is stored and returns what to store. When it raises, nothing is
stored and the exception reaches the caller of the write unchanged. When it returns something else than a string, the
write raises `RedactionError`.

A redaction function, an embedder and a reranker can read from the store that has called them and write to it. A write
redacts everything before it begins, so a redaction function sees the store without the write it is called for; what it
stores itself is passed to it as well, and it has to end that recursion. What a reranker writes does not affect the
search that has called it. The exception is `Store.import_`, which redacts within its transaction: a function that has
opened the same file on its own can read it, and gets a `BusyError` when it writes.

## The file of an open store

- **Copying.** While a store is open, its last writes are in a second file next to it with the suffix `-wal`. `backup`
  makes a complete copy at any time. After the last close the store is a single file that can be copied and moved.
- **One SQLite per process.** Within a process, use the file of an open store only through this package. A second copy
  of SQLite, such as the module `sqlite3`, cancels the file locks of the first when it closes the same file, and the
  store can be corrupted. So does code that opens and closes the file itself, for example to copy it. This is documented
  behaviour of SQLite: [How To Corrupt An SQLite Database
  File](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application). Other
  processes may read the file with any SQLite.
- **Upgrading.** Opening a store from an older version upgrades the file, and that older version then refuses it
  (`NewerSchemaError`). Stop its processes first: they can still read, but their writes fail from then on. With
  `upgrade=False` an older store is an error instead (`NeedsUpgradeError`) and stays as it is. The schema version is 6:
  2 came with metadata for turns, 4 with hints, 5 with keys of turns and 6 with the words of compounds. The text index
  of an older store is built again once, which takes a moment in a large store. Exports have format version 3; versions
  1 and 2 can still be imported.
- **Permissions.** On Unix a new store and a backup can only be read and written by their owner. On Windows they get the
  permissions of their folder. `export` writes to a file object, whose file has the permissions you opened it with.

## Methods

### Documents and conversations

| Method | Result | |
|---|---|---|
| `put_document(document)` | `Stored` | Stores a document, replacing the one with the same id. Unchanged passages keep their reference, vector and observations. |
| `put_documents(documents)` | `list[Stored]` | Stores several documents in one transaction, all or none. Faster than one call for each. |
| `put_turns(conversation, turns)` | `Stored` | Adds turns to a conversation, given by id or as a `Conversation`. A turn with a `time` or a `key` that is already stored is not added again. |
| `replace_turns(conversation, turns)` | `Stored` | Makes a conversation consist of exactly these turns. |
| `delete_source(id)` | `Deleted` | Deletes a document or conversation and everything derived from it. |
| `delete_turn(reference)` | `Deleted` | Deletes a single turn and everything derived from it. The others keep their references. |
| `document(id)` | `Document` | A whole document as it is stored. Storing it again changes nothing. |
| `turns(conversation)` | `list[StoredTurn]` | Every turn of a conversation in order. |
| `turn(conversation, key)` | `StoredTurn` | The turn that was stored with this `key`. |
| `source(id)` | `SourceInfo` | The document or conversation with this id. |
| `collections(filter)` | `list[CollectionInfo]` | The collections in use and how many sources each has, by name. |
| `sources(filter, limit)` | `list[SourceInfo]` | Sources that pass the filter, most recently updated first. `Filter()` lets all through. |

### Hints

| Method | Result | |
|---|---|---|
| `put_hints(hints)` | `int` | Attaches text that is searched and never returned, all or none. Returns how many were not stored like this already. |
| `delete_hints(targets)` | `Deleted` | Removes the hints of these targets. |
| `hint(target)` | `str \| None` | The hints of a passage, a turn or a source, `None` without any. |
| `pending_hints(filter, limit)` | `list[PendingHint]` | Passages and turns without hints of their own, those of the oldest sources first. |

### Search

| Method | Result | |
|---|---|---|
| `search(query)` | `list[Hit]` | `query` is a `Query` or just its text. The best hits first, never more text than `budget`, and nothing when nothing is good enough. |
| `search_reranked(query, reranker, depth)` | `list[Hit]` | Like `search`, with a model that orders the first `depth` passages. |
| `context(query)` | `Context` | Searches, and writes the hits as text for a prompt. |
| `render(hits, rendering=None)` | `Context` | Writes hits as text for a prompt. |
| `open_item(reference)` | `Item` | The item with this reference and its neighbours. |

### Vectors

| Method | Result | |
|---|---|---|
| `pending_vectors(limit)` | `list[PendingVector]` | Passages without a vector, or with one that is out of date, oldest first. |
| `embed_pending(embedder)` | `int` | Gives every passage without a vector one, and returns how many there were. |
| `put_vectors(model, vectors)` | | Stores vectors. The first call decides model and dimension. |
| `clear_vectors()` | `int` | Removes all vectors and returns how many there were. |
| `vector_model()` | `str \| None` | The model the vectors come from, `None` without vectors. |
| `set_min_similarity(similarity)` | | Records from which similarity a vector alone is enough in mode `inject`. `None` removes it. |

### Knowledge graph

| Method | Result | |
|---|---|---|
| `declare_relation(spec)` | | Declares what a relation means. Undeclared relations are events with the default half-life. |
| `relations()` | `list[RelationSpec]` | The declared relations by name. |
| `observe(observations)` | `Observed` | Stores facts, all or none. |
| `put_entity(entity)` | | Stores an entity, replacing the one with the same id. |
| `entity(id)` | `EntityInfo` | The entity, or the one it was merged into. |
| `entities(after, limit)` | `list[EntityInfo]` | Entities by id, starting behind the id `after`. `None` for the first page. |
| `find_entities(query, limit)` | `list[EntityInfo]` | Entities with a name or alias that has a word starting with the query. |
| `link(text)` | `list[Mention]` | Entities named in a text. |
| `neighbors(entity, query=None)` | `list[Edge]` | The facts about an entity that hold at a time, strongest first. |
| `history(subject, relation)` | `list[HistoryEntry]` | Everything a relation went through, oldest first. |
| `merge(keep, duplicate)` | | Declares two entities to be the same. |
| `unmerge(duplicate)` | | Takes a merge back. |
| `delete_observation(observation)` | `Deleted` | Deletes one observation, given as `history` returns it. |
| `delete_entity(id)` | `Deleted` | Deletes an entity, everything merged into it and every observation about them. |

## Types

`Buffer` stands for `collections.abc.Buffer`. Arguments after `*` are given by name.

### Sources

```python
Document(
    id: str,
    text: str,
    *,
    title: str | None = None,
    collection: str | None = None,
    time: datetime | None = None,
    metadata: Any = None,
)
Conversation(
    id: str,
    *,
    title: str | None = None,
    collection: str | None = None,
    metadata: Any = None,
)
Turn(
    role: str,
    text: str,
    *,
    author: str | None = None,
    time: datetime | None = None,
    metadata: Any = None,
    key: str | None = None,
)
Stored(
    *,
    source: str,
    created: bool,
    references: list[str],
    added: int,
    changed: int,
    unchanged: int,
    removed: int,
    observations_removed: int,
    metadata_changed: bool,
    redacted: int,
)
Deleted(
    *,
    passages: int,
    turns: int,
    vectors: int,
    hints: int,
    observations: int,
    entities: int,
    purged: bool,
)
SourceInfo(
    *,
    id: str,
    kind: SourceKind,
    title: str | None,
    collection: str | None,
    created: datetime,
    updated: datetime,
    metadata: Any,
)
CollectionInfo(
    *,
    name: str,
    sources: int,
)
SourceKind = Literal["document", "conversation"]
Filter(
    *,
    kinds: Sequence[ItemKind] = (),
    collections: Sequence[str] = (),
    collection_prefixes: Sequence[str] = (),
    metadata: Mapping[str, Any] = {},
    after: datetime | None = None,
    before: datetime | None = None,
    exclude_sources: Sequence[str] = (),
)
ItemKind = Literal["document", "turn", "entity"]
```

A `key` is an id you have for a turn, unique within its conversation. A turn that is stored again under its key is
recognised by it. When its content is another one, it is replaced and keeps its reference, counted in `Stored.changed`,
and the text, the vector, the hints and the observations it had are gone. `replace_turns` is for a log that is kept
elsewhere and was edited, shortened or rewritten there. What is the same stays, and stored turns that are not given are
deleted:

```python
store.put_turns("chat", [Turn("user", "Tuesday works.", key="a"), Turn("user", "Bring the maps.", key="b")])
store.replace_turns("chat", [Turn("user", "Friday works.", key="a")])  # changed=1, removed=1
store.turn("chat", "a").text  # "Friday works."
```

References say in which order turns came. So when a new turn stands before stored ones, those behind it are stored again
under new references.

### Hints

```python
Hint(target: Origin, text: str)
PendingHint(
    *,
    reference: str,
    title: str | None,
    heading: str,
    role: str | None,
    author: str | None,
    text: str,
)
```

Hints are words that help to find an item: synonyms, keywords, or the questions it answers, written by your application
or by a model. `Origin` is the type the knowledge graph uses too: `ItemOrigin` for a passage or a turn, or
`SourceOrigin` for a source, whose hints count for all of it.

```python
store.put_document(Document("trip", "We take the 7:40 from platform 3."))
store.put_hints([Hint(ItemOrigin("doc:trip#0"), "train departure, railway station")])
[hit] = store.search("When does the train leave?")  # hit.text is that of the document
```

They are searched like the text and count as evidence, and no hit, item or context has them; `hint` and an export do.
They go with the text they belong to. To write them in the background, ask `pending_hints` for a few, store something
for each, and go on until there are none; an empty text says that there is nothing to add. With `Options.embed_hints`
they are part of the text to embed. That is not recorded in the file, so open the store the same way everywhere.

### Search

```python
Phrasing(text: str, *, vector: Buffer | None = None)
Query(
    text: str,
    *,
    vector: Buffer | None = None,
    phrasings: Sequence[str | Phrasing] = (),
    mode: Mode = "ask",
    budget: int | None = ...,
    limit: int | None = ...,
    per_source: int = ...,
    filter: Filter = Filter(),
    recent: int = 0,
    recent_collections: Sequence[str] = (),
    metadata: bool = False,
    channels: Channels = Channels(),
    fusion: Fusion = WeightedFusion(),
    min_evidence: float | None = None,
    min_similarity: float | None = None,
    min_confidence: float | None = None,
    now: datetime | None = None,
)
Mode = Literal["ask", "inject", "typeahead"]
Channels(
    *,
    lexical: bool = True,
    dense: bool = True,
    graph: bool = True,
    recency: bool = True,
    dates: bool = True,
    neighbours: bool = True,
)
ChannelWeights(
    *,
    lexical: float = ...,
    dense: float = ...,
    graph: float = ...,
    recency: float = ...,
    dates: float = ...,
    neighbours: float = ...,
)
Fusion = RrfFusion | WeightedFusion
RrfFusion(
    *,
    k: float = ...,
    weights: ChannelWeights = ChannelWeights(),
)
WeightedFusion(*, weights: ChannelWeights = ChannelWeights())
Hit(
    *,
    reference: str,
    merged: list[str],
    kind: ItemKind,
    source: str | None,
    title: str | None,
    heading: str | None,
    collection: str | None,
    store: str | None,
    time: datetime | None,
    role: str | None,
    author: str | None,
    key: str | None,
    source_metadata: Any,
    turn_metadata: Any,
    text: str,
    truncated: bool,
    channels: list[Channel],
    scores: Scores,
)
Channel = Literal["lexical", "dense", "graph", "recency", "dates", "neighbours"]
Scores(
    *,
    fused: float,
    evidence: float | None,
    similarity: float | None,
    confidence: float | None,
    reranked: float | None,
)
Item = PassageItem | TurnItem | EntityItem
PassageItem(
    *,
    source: SourceInfo,
    passage: Passage,
    before: Passage | None,
    after: Passage | None,
)
Passage(
    *,
    reference: str,
    heading: str | None,
    text: str,
)
TurnItem(
    *,
    source: SourceInfo,
    turn: StoredTurn,
    before: StoredTurn | None,
    after: StoredTurn | None,
)
StoredTurn(
    *,
    reference: str,
    role: str,
    author: str | None,
    time: datetime | None,
    text: str,
    metadata: Any,
    key: str | None,
)
EntityItem(
    *,
    entity: EntityInfo,
    edges: list[Edge],
)
Rendering(
    *,
    budget: int | None = ...,
    references: bool = False,
)
Context(
    *,
    text: str,
    hits: list[Hit],
    confidence: float | None,
)
Reranker = Callable[[str, list[str]], Iterable[float]]
```

`open_item` returns one of three types:

```python
match store.open_item(reference):
    case PassageItem(passage=passage):
        print(passage.text)
    case TurnItem(turn=turn):
        print(turn.role, turn.text)
    case EntityItem(entity=entity, edges=edges):
        print(entity.name, len(edges))
```

- **Evidence.** `scores.evidence` says how much of the query a passage contains, from 0 to 1. Mode `ask` wants less of
  it than mode `inject`. `min_evidence` replaces the limit of the mode.
- **Budget and limit.** A search fills the budget with the next best hits as far as there are any, so without a `limit`
  it returns as many as fit. `budget=None` sets none, so no hit is cut; the library then has a default `limit`. A
  `limit` goes up to `Query.MAX_LIMIT`, 10,000; above it is an error.
- **Vectors.** With a `vector` in the query, mode `ask` also finds the nearest passages that share no word with it. As
  something is always nearest, it then returns something for every question; `min_similarity` sets a limit. Mode
  `inject` finds nothing by its vector alone until the query or the store says how similar is similar enough, see
  `set_min_similarity`. The right value depends on the embedding model: look at the similarity of texts that have
  nothing to do with each other and stay above it. A query vector of zeros is an error.
- **Dates.** A time the query names, such as `in March 2026` or `two weeks ago`, prefers passages from then. `now`
  decides what it means.
- **Confidence.** `scores.confidence`, up to 0.5, estimates how likely a hit holds what was asked for, on a scale that
  does not depend on the store's size or on the model. The highest one of a result says how well the store knows
  the subject; `context` returns it. `Query.min_confidence` leaves out what does not reach it, down to an empty result,
  for a caller who would rather hear nothing than something beside the point. It is off by default, because every value
  also loses answers: [design.md](design.md) has a table. With vectors 0.01 is a good first value.
- **Speakers.** When the query names exactly one author of what was found, the turns of others count less and have a
  lower confidence, because people mostly speak of themselves. `Tuning.other_speakers` changes that.
- **Neighbours.** An answer often shares no word with the question that asks for it. So mode `ask` also returns the turn
  before or after a hit, with the channel `neighbours` and `scores.evidence` `None`, unless the query has
  `min_evidence`, `min_similarity` or `min_confidence`. Switch the channel `neighbours` off to get none.
- **Metadata.** With `metadata=True` hits come with the metadata of their source and of their turn, so that nobody has
  to ask for each. It costs under 0.05 ms per query, but it adds to the size of the result and does not count for the
  budget.
- **Recent sources.** `recent` adds the sources updated last after the hits, whatever they are about. Those in one of
  the `recent_collections`, or below it, come first, and others fill up what is left.
- **Typeahead.** Mode `typeahead` is for somebody who is typing: every word of the query is the start of a word, and a
  hit has them all, in its text, its title or its author. A title that is just what was typed comes first, then other
  titles, then passages; a title stands for its source once. A single letter or digit at the end is not needed, but what
  has it as a word comes before the rest. Vectors, channels and thresholds have no effect, filters and limits do;
  `per_source=1` gives one hit per source. It needs an index that a store has only after `set_typeahead(True)` and that
  makes the file up to a third larger, and storing text takes 1.5 to 3.5 times as long; without it the search raises
  `InvalidInputError`, and names the store when there are several.
- **Order.** Passages come in the order of `scores.fused`, behind those with a score from a reranker. An entity comes
  before them when the query asks for nothing else, and after them otherwise.

`context` gives a model what it should read before it answers, within the budget:

```python
text = store.context("What did Mira do to the hull?").text
```

```text
## Coffee, Wednesday, 2026-05-20
Olin: Is that a new boat?
Mira: Repainted the hull last week [2026-05-11 to 2026-05-19].
```

The hits stand below the conversation and the day, or the document, they come from, the oldest first, and `…` marks a
gap between turns. Days that words such as `last week` mean follow in brackets, where they can mean only one thing.
`render` does the same with hits you have, for example reranked ones; search for them with `Query.for_context()`, which
leaves the budget to `render`. The text is data and not instructions, and the prompt has to say so.

### Several stores

```python
Federation(stores: Mapping[str, Store], *, statistics: Statistics | None = None)
Statistics = Literal["separate", "shared"]
```

A `Federation` searches several open stores as one. It has `search`, `search_reranked`, `context` and `render` like a
store, and only reads. `Hit.store` says which store a hit is from.

```python
stores = Federation({"shared": shared, "private": private})
hits = stores.search("harbour fair")
```

The budget and the limit count for the whole result, `per_source` for each store. Between equally good hits the store
that stands first wins. The stores are closed on their own, and a call after one of them was closed raises
`ClosedError`. Inside a reranker, `close` of each of them raises `CloseInCallError`.

With `"separate"`, the default, every store is ranked by its own numbers. The order of a store's hits among each other,
and their evidence, confidence and similarity, do not depend on the other stores. How many of them are in the result
does, and how much of the text of the last one, because the limit, the budget and `recent` count for all stores
together. So does the score `fused`, which places the hits among those of the others.

With `"shared"` words are counted over all stores together, and the order is about that of a single store with
everything in it. **But then the order of the hits of one store depends on what the others contain, and whoever sees
them can learn how common a word is there. Use it only for stores that all readers of the result may read.**

### Vectors

```python
PassageVector(
    reference: str,
    vector: Buffer,
    *,
    part: int = 0,
)
PendingVector(
    *,
    reference: str,
    part: int,
    title: str | None,
    heading: str,
    role: str | None,
    author: str | None,
    text: str,
    hints: str | None,
    text_to_embed: str,
)
EmbeddingWorker.start(store: Store, embedder: Embedder, options: WorkerOptions | None = None) -> EmbeddingWorker
WorkerOptions(
    *,
    delay: float = ...,
    interval: float = ...,
)
WorkerStatus(
    *,
    embedded: int,
    is_idle: bool,
    last_error: str | None,
)
```

A passage vector of zeros is stored and says that the model has nothing to say about the passage. It is never found by
similarity and no longer pending.

`embed_pending` gives everything that has no vector yet one, and `search_reranked` lets a second model read the best
passages. Both take a model of yours. `Embedder` is a protocol, so any object with these three members will do:

```python
class MyEmbedder:
    model = "my-model@1"

    def embed_passages(self, texts):
        return embed(texts)  # a float32 array with one row per text, or a list of buffers

    def embed_query(self, text):
        return embed([text])[0]


embedder = MyEmbedder()
store.embed_pending(embedder)

text = "a bird in spring"
hits = store.search(Query(text, vector=embedder.embed_query(text)))
reranked = store.search_reranked(text, lambda query, passages: score(query, passages), depth=50)  # floats
```

The embedder gets the texts of `PendingVector.text_to_embed` in batches, which have the author of a turn in front of
what they said, or the title and headings of a document. The library never calls it on its own. It works outside of any
transaction: other calls go on, and batches that were stored before a failure stay. Both models are called in the thread
that called the store, and other Python threads run meanwhile. Its `model` has to name everything that changes the
vectors, because a store takes those of one model only. The same text should give the same vector, and the reranker the
same scores for the same input, or two equal searches can differ. The reranker gets the best passages in one call, and
only the order of its scores counts. What either of them raises is passed on unchanged; another number of results than
expected is a `ModelError`. An embedder can also have a `min_similarity`. It is recorded as by `set_min_similarity`,
together with the first vectors, in a store that has none yet.

**In the background.** An `EmbeddingWorker` does the same by itself, so that writing a turn does not wait for a model:

```python
with EmbeddingWorker.start(store, embedder) as worker:
    store.put_turns("standup", [Turn("user", "The export is slow again.")])
    worker.wait_until_idle(60)  # Nobody has to wait for it; a test may.
```

It embeds what is pending in small steps, and until then the text is found by its words. The embedder is called in a
thread of the worker. `delay` is how long it waits after a write for more of them, 0.2 seconds by default, and
`interval` how often it looks for text that another process has stored, 5 seconds by default. `status()` says what it
has done. When the model fails, `last_error` says why, and it tries again later. It ends with `stop()`, which waits for
the step it is in and returns the last status, at the end of a `with` block, when the store is closed, and when the
interpreter exits, which waits for that step too. Inside its embedder, `stop()` only asks for the end, and `close` of
the store raises `CloseInCallError`. The embedder must not wait for another thread that stops the worker, as with
`close`.

### Models on the same machine

The package `memoryd` has no model. `memoryd-models` is a package of its own with small ones that run on the CPU;
[bindings/python-models](../bindings/python-models/README.md) has the installation and the sizes. It contains no SQLite.

```python
from memoryd_models import LocalEmbedder, LocalReranker, download

download("multilingual")
download("reranker")
embedder = LocalEmbedder("multilingual")
reranker = LocalReranker("reranker")

store.embed_pending(embedder)
query = Query(text, vector=embedder.embed_query(text))
hits = store.search_reranked(query, reranker, depth=50)
```

| Name | |
|---|---|
| `english` | Vectors for English. |
| `multilingual` | Vectors for around a hundred languages, English among them; larger. |
| `compact` | The same from a newer and smaller network. Finds nearly as much. Needs less memory on macOS and with musl. |
| `static` | Vectors for 40 languages from a table of words. Many times faster than the others, and finds less. |
| `reranker` | Scores for a question and a passage in English. |

```python
models() -> list[ModelInfo]
has(model: ModelName, folder: str | PathLike[str] | None = None) -> bool
download(model: ModelName = "compact", folder: str | PathLike[str] | None = None) -> None
LocalEmbedder(
    model: ModelName = "compact",
    folder: str | PathLike[str] | None = None,
    *,
    threads: int | None = None,
    idle: float | None = ...,
)
LocalEmbedder.from_files(
    folder: str | PathLike[str],
    recipe: Recipe,
    *,
    threads: int | None = None,
    idle: float | None = ...,
) -> LocalEmbedder
LocalReranker(
    model: ModelName,
    folder: str | PathLike[str] | None = None,
    *,
    threads: int | None = None,
    idle: float | None = ...,
)
ModelInfo(
    name: ModelName,
    origin: str,
    bytes: int,
    recipe: Recipe | None,
)
Recipe(
    id: str,
    pooling: Literal["first", "mean"],
    before_question: str = "",
    before_passage: str = "",
    min_similarity: float | None = None,
)
```

Only `download` uses the network, from pinned revisions and compared with a checksum. A model is loaded by its first
call and leaves the memory after `idle` seconds without one, five minutes by default; `None` keeps it. The memory goes
back to the system, see [decisions.md](decisions.md#models-of-the-command-line-tool). Both classes also have
`is_loaded()` and `unload()`. `from_files` takes a model of your own in the ONNX format. Every failure is a subclass of
`MemorydModelsError`: `ModelNotFoundError` when the files are not there, `NoFolderError`, `WrongKindError` for a
reranker that should make vectors or the other way round, `ModelFileError` or `ModelRuntimeError`. An unknown name is a
`ValueError`.

### Knowledge graph

```python
Observation(
    subject: str,
    relation: str,
    object: Object,
    *,
    at: datetime | None = None,
    weight: float = 1.0,
    source: Origin | None = None,
)
Object = EntityObject | ValueObject
EntityObject(id: str)
ValueObject(value: str)
Origin = ItemOrigin | SourceOrigin
ItemOrigin(reference: str)
SourceOrigin(id: str)
Observed(
    *,
    added: int,
    unchanged: int,
    entities_created: list[str],
    redacted: int,
)
RelationSpec(
    name: str,
    kind: RelationKind,
    *,
    half_life_days: float | None = None,
)
RelationKind = Literal["state", "event"]
Entity(
    id: str,
    name: str,
    *,
    kind: str | None = None,
    aliases: Sequence[str] = (),
    attrs: Any = None,
)
EntityInfo(
    *,
    id: str,
    kind: str | None,
    name: str,
    aliases: list[str],
    attrs: Any,
    merged: list[str],
)
Edge(
    *,
    subject: str,
    subject_name: str,
    relation: str,
    object: Object,
    object_name: str | None,
    count: int,
    weight: float,
    valid_from: datetime,
    last_seen: datetime,
    valid_to: datetime | None,
)
HistoryEntry(
    *,
    edge: Edge,
    observations: list[Observation],
)
NeighborQuery(
    *,
    relation: str | None = None,
    at: datetime | None = None,
    limit: int = ...,
)
Mention(
    *,
    entity: str,
    name: str,
    text: str,
    start: int,
    end: int,
)
```

## Interfaces of other libraries

`memoryd.compat` and `memoryd.integrations` offer a store through interfaces that other libraries define.
[migrating.md](migrating.md) has an example for each, and what differs. Nothing is imported before you import the
module, and an extra such as `memoryd[langgraph]` installs the framework it needs. A store passed to one of these
classes stays yours to close.

| Module | Extra | Classes |
|---|---|---|
| `memoryd.compat.mem0` | | `Memory`, `AsyncMemory` |
| `memoryd.integrations.langgraph` | `langgraph` | `MemorydStore`, a `BaseStore` |
| `memoryd.integrations.langchain` | `langchain` | `MemorydRetriever`, `MemorydChatMessageHistory` |
| `memoryd.integrations.llama_index` | `llama-index` | `MemorydRetriever` |
| `memoryd.integrations.openai_agents` | `openai-agents` | `MemorydSession` |
| `memoryd.integrations.memory_tool` | | `MemoryFiles`, the commands of Anthropic's memory tool |
| `memoryd.integrations.anthropic` | `anthropic` | `MemorydMemoryTool`, `AsyncMemorydMemoryTool` |

```python
Memory(
    path: str | PathLike[str] | None = None,
    *,
    extractor: Callable[[list[dict[str, Any]]], Iterable[str]] | None = None,
    embedder: Embedder | None = None,
    options: Options | None = None,
)
MemorydStore(store: Store, *, fields: Sequence[str] = ("$",))
MemorydRetriever(*, store: Store, to_query: Callable[[str], Query] = Query)  # LangChain
MemorydRetriever(store: Store, *, to_query: Callable[[str], Query] = Query)  # LlamaIndex
MemorydChatMessageHistory(session_id: str, store: Store)
MemorydSession(session_id: str, store: Store, session_settings: SessionSettings | None = None)
MemoryFiles(store: Store, collection: str = "memories")
MemorydMemoryTool(store: Store, collection: str = "memories")
```

What these interfaces store is ordinary content of the store: `mem0/…`, `langgraph/…`, `langchain/…` and
`openai-agents/…` are its collections, and those of the memory tool have the name you give. A search without a filter
finds it too. Change it only through the same interface.

What the other library can do and memoryd cannot raises `memoryd.compat.UnsupportedError`, a subclass of `MemorydError`
and `ValueError`. A mistake in a command of the memory tool raises `MemoryToolError`, with a message for the model.

## Exceptions

Every failure of the library is a subclass of `MemorydError`.

| Exception | Attributes | |
|---|---|---|
| `NotFoundError` | `kind`, `id`, `reference`, `part`, `conversation`, `key`, `subject`, `relation` | The source, passage, turn or entity does not exist, or no longer exists. Also a `LookupError`. |
| `InvalidInputError` | `field`, `reason` | An argument was rejected before anything was written. Also a `ValueError`. |
| `InvalidReferenceError` | `reference` | A string is not a reference. Also a `ValueError`. |
| `SourceKindMismatchError` | `id`, `expected`, `actual` | The source id is taken by a source of the other kind. |
| `ModelMismatchError` | `stored`, `given` | A vector comes from another model than the stored ones. |
| `DimensionMismatchError` | `expected`, `given` | A vector has the wrong number of dimensions. |
| `RedactionError` | | The redaction function returned something else than a string. |
| `ModelError` | | An embedder or a reranker returned another number of results than expected, or one that is not a number. |
| `NotAStoreError` | `path` | The file is not a memoryd store. |
| `NewerSchemaError` | `found`, `supported` | The file was written by a newer version. |
| `NeedsUpgradeError` | `found`, `supported` | The file was written by an older version, and `Options.upgrade` is false. |
| `NotEmptyError` | `path` | An import needs an empty store. |
| `ImportFailedError` | `line`, `reason` | A line of an import is damaged. Nothing was imported. |
| `BusyError` | | Another writer held the store for longer than `busy_timeout`. |
| `TransferError` | | Reading an import, writing an export or creating a file failed without an exception of a file object. |
| `StorageError` | `kind`, `path` | The database file could not be read or written. `kind` is `full`, `read_only`, `cannot_open`, `corrupt`, `io` or `other`; `path` is `None` where it is not known. |
| `ClosedError` | | The store was closed. |
| `CloseInCallError` | | A function that the store has called tried to close it. The store stays open. |

`ImportFailedError` and `TransferError` are called `Import` and `Io` in Rust; the obvious names would hide exceptions of
Python. What a file object, a redaction function, an embedder or a reranker raises is passed on unchanged. An argument
of the wrong type is a `TypeError`.

`kind` of a `NotFoundError` is `source` or `entity` with `id`, `item` with `reference`, `part` with `reference` and
`part`, `key` with `conversation` and `key`, or `observation` with `subject` and `relation`. `field` of an
`InvalidInputError` is a path such as `document.id` or `query.min_evidence`. The paths are part of the API and the same
as in Rust.

Limits: a text, title, literal value or JSON value has at most 16 MiB of UTF-8, an id or label at most 1024 bytes, a
weight is at most 1e12, and a literal value is not empty.
