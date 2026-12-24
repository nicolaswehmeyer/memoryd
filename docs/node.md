# Node.js API

The package `memoryd` mirrors the Rust library: the same methods and options, in camelCase. Every method and field is
documented in `index.d.ts`, so an editor shows this reference too. Installation and a quickstart are in
[bindings/node](../bindings/node/README.md).

```js
import { Store, MemorydError } from 'memoryd'
```

`require('memoryd')` works as well.

## Conventions

- **Promises.** A method returns a promise and works on the thread pool of Node.js. Every method has a twin with the
  suffix `Sync` that blocks the event loop, as in `node:fs`. Both exist because any call can take long: a write waits
  for other writers, a read can load all vectors. Only `embedPending` and `searchReranked` have no twin: they wait for
  functions of yours, which need the event loop.
- **Thread pool.** The pool has four threads and is shared with `node:fs`, `dns.lookup` and others. Writes to one store
  run one after the other, so many writes at once occupy the pool. Put many turns into one `putTurns` call, or raise
  `UV_THREADPOOL_SIZE`.
- **Times** are `Date` objects in both directions.
- **References** are strings: `doc:<source>#<n>`, `turn:<source>#<n>`, `entity:<id>`.
- **Vectors** are `Float32Array` objects. They are copied once, before the call returns, so an array can be reused.
- **JSON data** (`metadata`, `attrs`) is stored the way `JSON.stringify` writes it. It is typed `unknown`.
- **Fields without a value** are left out of results. Leave them out of arguments too, or pass `undefined`; `null` is
  not accepted there.
- **Sizes** such as `budget` count Unicode code points. The `length` of a string counts UTF-16 units.
- Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to label
  it as such.

## Opening and closing

| Method | Result | |
|---|---|---|
| `Store.open(path, options?)` | `Store` | Opens a store, creating or upgrading the file. |
| `Store.import(path, file, options?)` | `Store` | Creates a store from the export in `file`. |
| `export(file)` | | Writes everything as JSON Lines to a new file, as private as a store. Never overwrites one. |
| `close()` | | Closes the store and reports what goes wrong. Waits for the calls made before, which end with their real results. |
| `backup(path)` | | Writes a complete copy to a new file while the store is in use. Never overwrites one. |
| `purge()` | `boolean` | Empties the write-ahead log after a deletion with `purged: false`. False when a reader still kept it. |
| `stats()` | `Stats` | Counts and sizes. |
| `setLanguages(languages)` | | Changes the languages and builds the text index again if they differ. |
| `setPassageSizes(sizes)` | | Changes the sizes text is split into from now on. What is left out gets its default. |

`Store` has no public constructor. Where the syntax is available, `await using store = await Store.open(path)` closes it
when the block ends. A store that is garbage collected is closed too, but nobody knows when, and errors are lost.

`closeSync()` fails with `INVALID_INPUT` while calls that returned a promise are still running, because some of them may
need the event loop to finish.

**Closing and your own functions.** `close()` waits for calls, and calls can wait for an embedder, a reranker or a
redaction function of yours. So that they never wait for each other:

- Inside an embedder or a reranker, `close()` of the store that has called it fails with `CLOSE_IN_CALL`, also after an
  `await`, and the store stays open. A redaction function returns before anything it has started, so a `close()` in it
  simply happens after the call.
- **Do not wait in such a function for a `close()` that was called elsewhere**, for example for a promise that another
  part of the program keeps. That cannot be noticed, and both wait forever.
- It can call the store. Once `close()` has been called these calls fail with `CLOSED`, and the call that is running
  still ends.

```ts
interface Options {
  languages?: Array<Language>
  redaction?: 'default' | 'off' | ((text: string) => string)
  busyTimeout?: number
  tuning?: Tuning
}

interface Tuning {
  passages?: PassageSizes
  columns?: ColumnWeights
  saturation?: number
  lengthPenalty?: number
  lengthPrior?: number
  commonTermShare?: number
  commonMatches?: number
  maxQueryTerms?: number
  maxMatches?: number
  minPrefixChars?: number | null
  prefixWeight?: number
  minCollection?: number
  evidenceTerms?: number
  askGate?: number
  injectGate?: number
  injectMinTerms?: number
  askSimilarity?: number
  injectSimilarity?: number
  otherSpeakers?: number
  candidates?: number
  candidatesPerSource?: number
  graphEdges?: number
}

interface PassageSizes {
  tail?: number
  targetMin?: number
  targetMax?: number
  max?: number
}

interface ColumnWeights {
  title?: number
  heading?: number
  body?: number
  exact?: number
  author?: number
}

type Language = 'da' | 'de' | 'en' | 'es' | 'fr' | 'it' | 'nl' | 'no' | 'pt' | 'sv'

interface Stats {
  documents: number
  conversations: number
  turns: number
  passages: number
  entities: number
  observations: number
  edges: number
  vectors: number
  vectorModel?: string
  vectorDimension?: number
  vectorMinSimilarity?: number
  languages: Array<Language>
  passageSizes: Required<PassageSizes>
  schemaVersion: number
  fileBytes: number
}
```

What is left out has the default of the library. The values are not repeated here: those of `Tuning`, `Query.perSource`,
`Fusion` and `ChannelWeights`, and how they were chosen, are in [benchmarks.md](benchmarks.md); the others are constants
of the Rust types with the same names. `Tuning`, `PassageSizes` and `ColumnWeights` are experimental and can change in
any release. The passage sizes belong to the store: the option is used when the file is created, `setPassageSizes`
changes them later. `minPrefixChars: null` turns prefixes off.

A **redaction function** gets every text before it is stored and returns what to store. It is called on the event loop
while the write waits for it on another thread. That has two consequences:

- A store opened with a function refuses the `Sync` form of `import` and of every write that has something to redact,
  because it blocks the event loop the function needs. It fails with `INVALID_INPUT`. Reads, deletions of sources and
  other writes without text are not affected.
- An exception of the function rejects the promise of the write, unchanged, and nothing is stored. The function has to
  return a string, not a promise; anything else is the error `REDACTION`.

A redaction function, an embedder and a reranker can read from the store that has called them and write to it. A write
redacts everything before it begins, so a redaction function sees the store without the write it is called for; what it
stores itself is passed to it as well, and it has to end that recursion. What a reranker writes does not affect the
search that has called it. The exception is `Store.import`, which redacts within its transaction: a function that has
opened the same file on its own can read it, and gets `BUSY` when it writes.

## The file of an open store

- **Copying.** While a store is open, its last writes are in a second file next to it with the suffix `-wal`. `backup`
  makes a complete copy at any time. After the last close the store is a single file that can be copied and moved.
- **One SQLite per process.** Within a process, use the file of an open store only through this package. A second copy
  of SQLite, such as `node:sqlite` or `better-sqlite3`, cancels the file locks of the first when it closes the same
  file, and the store can be corrupted. So does code that opens and closes the file itself, for example to copy it. This
  is documented behaviour of SQLite: [How To Corrupt An SQLite Database
  File](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application). Other
  processes may read the file with any SQLite.
- **Upgrading.** Opening a store from an older version upgrades the file, and that older version then refuses it
  (`NEWER_SCHEMA`). The schema version is 3: 2 came with metadata for turns, and with 3 the text index is built again
  once, which takes a moment in a large store. Exports have format version 2; version 1 can still be imported.
- **Permissions.** On Unix a new store, a backup and an export can only be read and written by their owner. On Windows
  they get the permissions of their folder.

## Methods

### Documents and conversations

| Method | Result | |
|---|---|---|
| `putDocument(document)` | `Stored` | Stores a document, replacing the one with the same id. Unchanged passages keep their reference, vector and observations. |
| `putDocuments(documents)` | `Stored[]` | Stores several documents in one transaction, all or none. Faster than one call for each. |
| `putTurns(conversation, turns)` | `Stored` | Adds turns to a conversation, given by id or as a `Conversation`. A turn with a `time` that is already stored is not added again. |
| `deleteSource(id)` | `Deleted` | Deletes a document or conversation and everything derived from it. |
| `deleteTurn(reference)` | `Deleted` | Deletes a single turn and everything derived from it. The others keep their references. |
| `document(id)` | `Document` | A whole document as it is stored. Storing it again changes nothing. |
| `turns(conversation)` | `StoredTurn[]` | Every turn of a conversation in order. |
| `source(id)` | `SourceInfo` | The document or conversation with this id. |
| `collections(filter)` | `CollectionInfo[]` | The collections in use and how many sources each has, by name. |
| `sources(filter, limit)` | `SourceInfo[]` | Sources that pass the filter, most recently updated first. `{}` lets all through. |

### Search

| Method | Result | |
|---|---|---|
| `search(query)` | `Hit[]` | `query` is a `Query` or just its text. The best hits first, never more text than `budget`, and nothing when nothing is good enough. |
| `searchReranked(query, reranker, depth)` | `Hit[]` | Like `search`, with a model that orders the first `depth` passages. |
| `context(query)` | `Context` | Searches, and writes the hits as text for a prompt. |
| `render(hits, rendering?)` | `Context` | Writes hits as text for a prompt. |
| `openItem(reference)` | `Item` | The item with this reference and its neighbours. |

### Vectors

| Method | Result | |
|---|---|---|
| `pendingVectors(limit)` | `PendingVector[]` | Passages without a vector, oldest first. |
| `embedPending(embedder)` | `number` | Gives every passage without a vector one, and returns how many there were. |
| `putVectors(model, vectors)` | | Stores vectors. The first call decides model and dimension. |
| `clearVectors()` | `number` | Removes all vectors and returns how many there were. |
| `vectorModel()` | `string \| null` | The model the vectors come from, `null` without vectors. |
| `setMinSimilarity(similarity)` | | Records from which similarity a vector alone is enough in mode `inject`. `null` removes it. |

### Knowledge graph

| Method | Result | |
|---|---|---|
| `declareRelation(spec)` | | Declares what a relation means. Undeclared relations are events with the default half-life. |
| `relations()` | `RelationSpec[]` | The declared relations by name. |
| `observe(observations)` | `Observed` | Stores facts, all or none. |
| `putEntity(entity)` | | Stores an entity, replacing the one with the same id. |
| `entity(id)` | `EntityInfo` | The entity, or the one it was merged into. |
| `entities(after, limit)` | `EntityInfo[]` | Entities by id, starting behind the id `after`. `null` for the first page. |
| `findEntities(query, limit)` | `EntityInfo[]` | Entities with a name or alias that has a word starting with the query. |
| `link(text)` | `Mention[]` | Entities named in a text. |
| `neighbors(entity, query?)` | `Edge[]` | The facts about an entity that hold at a time, strongest first. |
| `history(subject, relation)` | `HistoryEntry[]` | Everything a relation went through, oldest first. |
| `merge(keep, duplicate)` | | Declares two entities to be the same. |
| `unmerge(duplicate)` | | Takes a merge back. |
| `deleteObservation(observation)` | `Deleted` | Deletes one observation, given as `history` returns it. |
| `deleteEntity(id)` | `Deleted` | Deletes an entity, everything merged into it and every observation about them. |

## Types

### Sources

```ts
interface Document {
  id: string
  title?: string
  text: string
  collection?: string
  time?: Date
  metadata?: unknown
}

interface Conversation {
  id: string
  title?: string
  collection?: string
  metadata?: unknown
}

interface Turn {
  role: string
  author?: string
  time?: Date
  text: string
  metadata?: unknown
}

interface Stored {
  source: string
  created: boolean
  references: Array<string>
  added: number
  unchanged: number
  removed: number
  observationsRemoved: number
  metadataChanged: boolean
  redacted: number
}

interface Deleted {
  passages: number
  turns: number
  vectors: number
  observations: number
  entities: number
  purged: boolean
}

interface SourceInfo {
  id: string
  kind: SourceKind
  title?: string
  collection?: string
  created: Date
  updated: Date
  metadata: unknown
}

interface CollectionInfo {
  name: string
  sources: number
}

type SourceKind = 'document' | 'conversation'

interface Filter {
  kinds?: Array<ItemKind>
  collections?: Array<string>
  collectionPrefixes?: Array<string>
  metadata?: Record<string, unknown>
  after?: Date
  before?: Date
  excludeSources?: Array<string>
}

type ItemKind = 'document' | 'turn' | 'entity'
```

### Search

```ts
interface Query {
  text: string
  vector?: Float32Array
  mode?: Mode
  budget?: number | null
  limit?: number
  perSource?: number
  filter?: Filter
  recent?: number
  channels?: Channels
  fusion?: Fusion
  minEvidence?: number
  minSimilarity?: number
  minConfidence?: number
  now?: Date
}

type Mode = 'ask' | 'inject'

interface Channels {
  lexical?: boolean
  dense?: boolean
  graph?: boolean
  recency?: boolean
  dates?: boolean
  neighbours?: boolean
}

interface ChannelWeights {
  lexical?: number
  dense?: number
  graph?: number
  recency?: number
  dates?: number
  neighbours?: number
}

type Fusion =
  | { kind: 'rrf'; k?: number; weights?: ChannelWeights }
  | { kind: 'weighted'; weights?: ChannelWeights }

interface Hit {
  reference: string
  merged: Array<string>
  kind: ItemKind
  source?: string
  title?: string
  heading?: string
  collection?: string
  time?: Date
  role?: string
  author?: string
  text: string
  truncated: boolean
  channels: Array<Channel>
  scores: Scores
}

type Channel = 'lexical' | 'dense' | 'graph' | 'recency' | 'dates' | 'neighbours'

interface Scores {
  fused: number
  evidence?: number
  similarity?: number
  confidence?: number
  reranked?: number
}

type Item =
  | { kind: 'document'; source: SourceInfo; passage: Passage; before?: Passage; after?: Passage }
  | { kind: 'turn'; source: SourceInfo; turn: StoredTurn; before?: StoredTurn; after?: StoredTurn }
  | { kind: 'entity'; entity: EntityInfo; edges: Array<Edge> }

interface Passage {
  reference: string
  heading?: string
  text: string
}

interface StoredTurn {
  reference: string
  role: string
  author?: string
  time?: Date
  text: string
  metadata: unknown
}

interface Rendering {
  budget?: number | null
  references?: boolean
}

interface Context {
  text: string
  hits: Array<Hit>
  confidence?: number
}

type Reranker = (query: string, passages: Array<string>) => Array<number> | Promise<Array<number>>
```

- **Evidence.** `scores.evidence` says how much of the query a passage contains, from 0 to 1. Mode `ask` wants less of
  it than mode `inject`. `minEvidence` replaces the limit of the mode.
- **Budget and limit.** A search fills the budget with the next best hits as far as there are any, so without a `limit`
  it returns as many as fit. `budget: null` sets none, so no hit is cut; the library then has a default `limit`. A
  `limit` goes up to 10,000, above it is an error.
- **Vectors.** With a `vector` in the query, mode `ask` also finds the nearest passages that share no word with it. As
  something is always nearest, it then returns something for every question; `minSimilarity` sets a limit. Mode `inject`
  finds nothing by its vector alone until the query or the store says how similar is similar enough, see
  `setMinSimilarity`. The right value depends on the embedding model: look at the similarity of texts that have nothing
  to do with each other and stay above it. A query vector of zeros is an error.
- **Dates.** A time the query names, such as `in March 2026` or `two weeks ago`, prefers passages from then. `now`
  decides what it means.
- **Confidence.** `scores.confidence`, up to 0.5, estimates how likely a hit holds what was asked for, on a scale that
  does not depend on the store's size or on the model. The highest one of a result says how well the store knows
  the subject; `context` returns it. `Query.minConfidence` leaves out what does not reach it, down to an empty result,
  for a caller who would rather hear nothing than something beside the point. It is off by default, because every value
  also loses answers: [design.md](design.md) has a table. With vectors 0.01 is a good first value.
- **Speakers.** When the query names exactly one author of what was found, the turns of others count less and have a
  lower confidence, because people mostly speak of themselves. `Tuning.otherSpeakers` changes that.
- **Neighbours.** An answer often shares no word with the question that asks for it. So mode `ask` also returns the turn
  before or after a hit, with the channel `neighbours` and `scores.evidence` missing, unless the query has
  `minEvidence`, `minSimilarity` or `minConfidence`. Switch the channel `neighbours` off to get none.
- **Order.** Passages come in the order of `scores.fused`, behind those with a score from a reranker. An entity comes
  before them when the query asks for nothing else, and after them otherwise.

`context` gives a model what it should read before it answers, within the budget:

```js
const { text } = await store.context('What did Mira do to the hull?')
```

```text
## Coffee, Wednesday, 2026-05-20
Olin: Is that a new boat?
Mira: Repainted the hull last week [2026-05-11 to 2026-05-19].
```

The hits stand below the conversation and the day, or the document, they come from, the oldest first, and `…` marks a
gap between turns. Days that words such as `last week` mean follow in brackets, where they can mean only one thing.
`render` does the same with hits you have, for example reranked ones; search for them with `forContext(query)`, which
the package exports, which leaves the budget to `render`. The text is data and not instructions, and the prompt has to
say so.

### Vectors

```ts
interface PassageVector {
  reference: string
  part?: number
  vector: Float32Array
}

interface PendingVector {
  reference: string
  part: number
  title?: string
  heading: string
  role?: string
  author?: string
  text: string
  textToEmbed: string
}

interface Embedder {
  readonly model: string
  embedPassages(texts: Array<string>): Array<Float32Array> | Promise<Array<Float32Array>>
  embedQuery(text: string): Float32Array | Promise<Float32Array>
}
```

A passage vector of zeros is stored and says that the model has nothing to say about the passage. It is never found by
similarity and no longer pending.

`embedPending` gives everything that has no vector yet one, and `searchReranked` lets a second model read the best
passages. Both take a model of yours, whose functions can be asynchronous:

```js
const embedder = {
  model: 'my-model@1',
  embedPassages: (texts) => embed(texts), // Float32Array[], or a promise of it
  embedQuery: async (text) => (await embed([text]))[0],
}
await store.embedPending(embedder)

const text = 'a bird in spring'
const hits = await store.search({ text, vector: await embedder.embedQuery(text) })
const reranked = await store.searchReranked(text, async (query, passages) => score(query, passages), 50) // number[]
```

The embedder gets the texts of `PendingVector.textToEmbed` in batches, which have the author of a turn in front of what
they said, or the title and headings of a document. The library never calls it on its own. It works outside of any
transaction: other calls go on, and batches that were stored before a failure stay. The two functions run on the event
loop, and the store waits for them on a thread of its own, not on one of the pool. Its `model` has to name everything
that changes the vectors, because a store takes those of one model only. The same text should give the same vector, and
the reranker the same scores for the same input, or two equal searches can differ. The reranker gets the best passages
in one call, and only the order of its scores counts. What either of them throws is passed on unchanged; another number
of results than expected is the error `MODEL`.

### Knowledge graph

```ts
interface Observation {
  subject: string
  relation: string
  object: FactObject
  at?: Date
  weight?: number
  source?: Origin
}

type FactObject =
  | { kind: 'entity'; id: string }
  | { kind: 'value'; value: string }

type Origin =
  | { kind: 'item'; reference: string }
  | { kind: 'source'; id: string }

interface Observed {
  added: number
  unchanged: number
  entitiesCreated: Array<string>
  redacted: number
}

interface RelationSpec {
  name: string
  kind: RelationKind
  halfLifeDays?: number
}

type RelationKind = 'state' | 'event'

interface Entity {
  id: string
  kind?: string
  name: string
  aliases?: Array<string>
  attrs?: unknown
}

interface EntityInfo {
  id: string
  kind?: string
  name: string
  aliases: Array<string>
  attrs: unknown
  merged: Array<string>
}

interface Edge {
  subject: string
  subjectName: string
  relation: string
  object: FactObject
  objectName?: string
  count: number
  weight: number
  validFrom: Date
  lastSeen: Date
  validTo?: Date
}

interface HistoryEntry {
  edge: Edge
  observations: Array<Observation>
}

interface NeighborQuery {
  relation?: string
  at?: Date
  limit?: number
}

interface Mention {
  entity: string
  name: string
  text: string
  start: number
  end: number
}
```

`FactObject` is called `Object` in Rust. `start` and `end` of a `Mention` count code points: `[...text].slice(start,
end).join('')` gives the words.

## Interfaces of other libraries

Two modules offer a store through interfaces that others define. [migrating.md](migrating.md) has examples, and what
differs. Neither needs another package.

| Module | Exports | |
|---|---|---|
| `memoryd/compat/mem0` | `Memory`, `UnsupportedError` | The `Memory` of `mem0ai/oss`. |
| `memoryd/integrations/memory-tool` | `MemoryFiles`, `MemoryToolError` | The commands of Anthropic's memory tool, for the Anthropic SDK and the Vercel AI SDK. |

```ts
new Memory({ path?: string, extractor?, embedder?: Embedder, options?: Options })
new Memory(path: string, { extractor?, embedder?: Embedder, options?: Options }?)
new MemoryFiles(store: Store, collection?: string)
```

What they store is ordinary content of the store, in collections that start with `mem0/` and in the one you name for the
memory tool. A search without a filter finds it too. Change it only through the same interface. The Python package has
the same layout, so both can work on one store.

What mem0 can do and memoryd cannot is an `UnsupportedError` with the code `UNSUPPORTED`. A mistake in a command of the
memory tool is a `MemoryToolError`, with a message for the model.

## Errors

A failure of the library is a `MemorydError`, a subclass of `Error` with a stable `code` and the values of the message
in `details`.

| `code` | `details` | |
|---|---|---|
| `NOT_FOUND` | `kind`: `source` or `entity` with `id`, `item` with `reference`, `part` with `reference` and `part`, `observation` with `subject` and `relation` | The source, passage, turn or entity does not exist, or no longer exists. |
| `INVALID_INPUT` | `field`, `reason` | An argument was rejected before anything was written. |
| `INVALID_REFERENCE` | `reference` | A string is not a reference. |
| `SOURCE_KIND_MISMATCH` | `id`, `expected`, `actual` | The source id is taken by a source of the other kind. |
| `MODEL_MISMATCH` | `stored`, `given` | A vector comes from another model than the stored ones. |
| `DIMENSION_MISMATCH` | `expected`, `given` | A vector has the wrong number of dimensions. |
| `REDACTION` | | The redaction function returned something else than a string. |
| `MODEL` | | An embedder or a reranker returned something else than expected. |
| `NOT_A_STORE` | `path` | The file is not a memoryd store. |
| `NEWER_SCHEMA` | `found`, `supported` | The file was written by a newer version. |
| `NOT_EMPTY` | `path` | An import needs an empty store. |
| `IMPORT` | `line`, `reason` | A line of an import is damaged. Nothing was imported. |
| `BUSY` | | Another writer held the store for longer than `busyTimeout`. |
| `IO` | | Reading an import, writing an export or creating a file failed. |
| `STORAGE` | `kind`, `path` | The database file could not be read or written. `kind` is `full`, `readOnly`, `cannotOpen`, `corrupt`, `io` or `other`; `path` is there where it is known. |
| `CLOSED` | | The store was closed. |
| `CLOSE_IN_CALL` | | An embedder or a reranker tried to close the store that has called it. The store stays open. |
| `UNKNOWN` | | A failure this version of the package has no code for. |

`field` is a path such as `document.id` or `query.minEvidence`. The paths are part of the API and the same as in Rust,
in camelCase.

An argument of the wrong JavaScript type, such as a number for a string, throws an ordinary `Error` when the method is
called, also from the form that returns a promise. TypeScript finds these mistakes beforehand. What a redaction
function, an embedder or a reranker throws is passed on unchanged.

Limits: a text, title, literal value or JSON value has at most 16 MiB of UTF-8, an id or label at most 1024 bytes, a
weight is at most 1e12, and a literal value is not empty.
