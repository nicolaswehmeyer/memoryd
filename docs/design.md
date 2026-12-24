# memoryd design

This document describes what memoryd is, the decisions behind it and the evidence for each. Where no measurement
supports a decision, it says so. `decisions.md` has the alternatives and the details, `benchmarks.md` the measurements.

## What it is

memoryd is long-term memory for AI agents in one SQLite file. It stores three kinds of things and searches them
together:

- **Documents**: notes, wiki pages, any Markdown or plain text, split into passages.
- **Conversations**: turns of earlier sessions, kept verbatim.
- **A temporal knowledge graph**: entities and relations, each backed by observations that name their source and
  time, with validity intervals and decay.

It is a library with a small API, a command line tool and an MCP server. Nothing runs in the cloud, nothing calls a
model when you write, and there is no separate vector database.

## What it is not

- Not an agent runtime. It does not decide what to remember; the caller does.
- Not an extraction pipeline. It never rewrites what you store. Raw text is the source of truth and every derived
  fact points back to it.
- Not a hosted service.

## Why this shape

There are two ways to build memory for an agent. One extracts facts with a model when something is written: it
costs a model call per write, keeps the model's summary instead of the text, and its results depend on that model. The
other keeps the text and searches it. memoryd takes the second as its foundation (verbatim text, lexical search
first) and adds what raw text lacks: a graph that carries time and provenance, bounded recall, and deletion that
removes the text from the file. `docs/benchmarks.md` measures the graph against plain full-text search.

Consequences we accept:

- The graph is filled by the caller (an agent that states a fact, an importer that knows the structure of its
  source) or by an optional pass the caller runs. memoryd does not invent entities from prose.
- Dense retrieval is optional. The caller supplies vectors as plain numbers; without them everything works.
- Where a channel does not beat plain FTS5 over raw text on the public benchmarks, the README says so. The graph and the
  dense channel add little there, see `benchmarks.md`.

## Principles

1. **One file.** A closed store is one SQLite database: copy it, move it, delete it. While it is open, SQLite keeps
   the last writes in a second file, `<store>-wal`, and an index of it in a third, `<store>-shm`. A copy of the
   database file alone then misses them, so an open store is copied with `backup`, which runs beside reads and writes.
2. **Writes are deterministic and cannot fail silently.** The same text gives the same passages, whatever was stored
   before. Every write returns what it stored or an error.
3. **Everything has a source.** A passage, a turn and an observation each carry the id of the source they came
   from. Deleting a source removes everything derived from it.
4. **Recall is bounded.** Every search takes a budget and returns at most that much text. A search that finds
   nothing good enough returns nothing.
5. **Stored text is untrusted.** memoryd returns it as data with its origin. It never executes, follows or
   interprets it.
6. **No network.** The library, the command line tool and the bindings have no network code. The MCP server speaks over
   stdin and stdout, and the runtime of its SDK is built without socket support. `cargo deny` refuses the crates that
   would bring it back.

## Data model

A **store** is a file. A store has **sources**; a source has a `kind` (`document` or `conversation`), a stable
caller-chosen `id`, optional `title`, `collection` (a free label for filtering, for example a project), `created`
and `updated` times, and free `meta` (JSON).

- A document source is split into **passages** at headings and blocks, to a target size. Which blocks end up together
  is decided by their content and not by their distance from the start, so an edit changes the passages around it and
  leaves the references, vectors and facts of the others alone.
- A conversation source holds **turns**: `role` (`user`, `assistant`, `tool`, `system` or a caller string),
  `author` (free string, optional), `time`, `text`. Turns are split into passages the same way when long.
- **Entities** have a `kind` (free string), a display `name`, `aliases`, and `attrs` (JSON).
- **Observations** are the only way facts enter the graph: `(subject, relation, object, at, weight, source?)`.
  The object is an entity or a literal value.
- **Relations** are declared once per store with their semantics: `event` (each observation counts, the edge's
  weight decays with a half-life in days) or `state` (a newer observation for the same subject closes the older one by
  setting `valid_to`; nothing is deleted). Undeclared relations default to `event` with a one-year half-life.
- **Edges** are derived from observations and kept incrementally: count, decayed weight, `valid_from` (the first
  observation), `last_seen`, `valid_to`.

References are stable strings: `doc:<source>#<n>`, `turn:<source>#<n>`, `entity:<id>`. A reference to a passage or a
turn that is gone returns `NotFound`, never a different item. An entity has the id its caller chose: after a merge the
id leads to the entity that was kept, and after a deletion it can be given again.

Isolation between tenants or privacy levels is by file: open a different store. Within a store `collection`
filters. This keeps term statistics from leaking between scopes and makes deletion of a scope the deletion of a
file.

## Storage

- SQLite through `rusqlite` with the bundled build, so the FTS5 version is ours on every platform.
- WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `secure_delete=ON`. One writer, many readers, across processes.
- **One SQLite per process.** Within a process a store must only be opened through this library. A second copy of
  SQLite, such as the `sqlite3` module of Python or `node:sqlite`, cancels the POSIX locks of the first when it closes
  the same file, and the store can be corrupted. So does code that opens and closes the file itself, for example to copy
  it. This is documented behaviour of SQLite: [How To Corrupt An SQLite Database
  File](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application). Other
  processes may read the file with any SQLite.
- On Unix new files are created with mode 0600. On Windows they get the permissions of their folder.
- Text index: FTS5 with columns `title`, `heading`, `body`, `exact`, `author`; tokenizer
  `unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'`. The additional token characters keep identifiers whole:
  `exact` holds them unsplit (paths, symbols, version numbers, error codes), so `parse_config` or `E0502` match as
  typed.
- Text is stored once. The FTS table is an external-content index over a view of the passages.
- Vectors, when the caller provides them: one `f32` little-endian blob per passage in a side table, with model
  name and dimension recorded per store. Search is an exact scan with SIMD-friendly loops, parallel over chunks.
  Embedded vector indexes for SQLite are pre-1.0 (December 2026), and an exact scan of a million vectors with 384
  dimensions has a median of 12 ms on the machine of `benchmarks.md`. The scan sits behind an internal trait so an index
  can replace it.
- A `meta` table records the schema version, the languages, the passage sizes and which text analysis wrote the index. A
  build with another analysis, for example with newer Unicode tables, builds the index again before it writes.
  Migrations are forward-only SQL steps run inside a transaction; opening a file from a newer version fails with a clear
  error.

## Text analysis

- Lowercase, Unicode NFKD fold, accents of Latin and Greek letters removed.
- Stemming through Snowball (`rust-stemmers`) for the store's configured languages; default English. A query term finds
  its stem and, from six characters on, longer words that start with it. Those count half. Identifiers go to `exact`
  unstemmed.
- Stop words per language from a small built-in list; a query that consists only of stop words is searched by their
  stems.
- Query terms that occur in more than a quarter of all passages are dropped while a rarer term remains.

## Retrieval

`search` runs up to four channels and fuses them:

1. **Lexical**: BM25 over the FTS index with column weights. The author of a turn is searched too, but the name alone is
   no evidence for the turn.
2. **Dense** (if the store has vectors and the caller passes a query vector): cosine similarity.
3. **Graph**: entities named in the query are linked through aliases without a model. Their current facts count when the
   query names more of them than the entity: the entity at the other end, or a word of the relation or the object. The
   passages these facts were found in are candidates, and the entities are hits with these facts as text. When the
   query is nothing but names, every fact about them counts.
4. **Recency**: the most recently updated sources, as a weak prior and, on request, as separate rows.

Fusion is reciprocal rank fusion by default (`k = 5`); a weighted sum is available for callers who tune. An entity comes
before the passages when the query asks for nothing else, and after them otherwise. After fusion:

- **Gates**, described below. What passes none of them is dropped.
- **Diversity**: at most `per_source` hits per source (default 8), adjacent passages merged.
- **Budget**: hits are packed into `budget` Unicode scalar values. A merged hit that does not fit loses its weakest
  passages first; the best passage stays and is cut at a sentence end when it does not fit alone.
- Each hit carries its reference, source, title, time, author or role, the channels that found it and its scores.

### What is good enough

BM25 orders passages well, but its value says nothing about whether the best passage is any good: it falls with the
length of a passage compared with the others in the store, and the weight of a word relative to the rarest possible word
falls with the size of the store. So the gate has a measure of its own, **evidence**:

```text
idf(t)      = ln(1 + (N - df(t) + 0.5) / (df(t) + 0.5)),  N = max(passages, 100)
evidence(p) = sum of idf(t) over the query terms p contains
              / max(sum of idf(t) over the 6 heaviest query terms, idf of a term in a quarter of all passages)
```

- A passage contains a term or it does not. Neither how often nor in how long a text matters. A longer word that only
  starts with the stem counts half, and terms that name the author of the turn do not count.
- It is a share of what the query asks for, from 0 to 1. A query of one term gives 1 for every passage with it, in a
  store of a hundred passages and in one of a million, unless the term is in more than a quarter of them.
- A term that occurs nowhere counts below the line like one that occurs once. A question mostly about things the store
  has never heard of is not answered by the one word it knows.
- Only the heaviest terms count below the line, so a pasted page does not have to be matched in full.
- A word in more than a quarter of the passages gives less the more common it is, down to nothing for one that is
  everywhere.

`Mode::Ask` (the agent asked) wants an evidence of 0.15. `Mode::Inject` (unasked context) wants 0.75, because text
nobody asked for costs more when it is wrong than when it is missing. It can also ask for a number of different terms
(`Tuning::inject_min_terms`), which is 1 by default.

The other channels have gates of their own. A vector alone is enough only from a similarity the caller has set, for the
query or the store: how similar unrelated texts are differs so much between embedding models that no default would hold.
Without it a vector changes the order of what the other channels find. A passage from the graph channel has passed its
gate with the fact that supports it; for injection it also needs the evidence `Mode::Ask` wants.

`open_item(reference)` returns the item with its neighbours (the turn before and after, the surrounding passages).

Filters: `kinds`, `collections`, `after`, `before`, `exclude_sources`.

**What is tuned and what is not.** The defaults were chosen on the development halves of the benchmarks below;
`docs/benchmarks.md` has every value that was tried. The weights of titles and headings are starting values that no
measurement supports or contradicts, because neither benchmark has any. `Tuning` stays experimental and is not covered
by the promise of semantic versioning.

## Graph queries

- `link(text)`: entity mentions in a text, without a model.
- `entity(id)`, `find_entities(query)`, `entities(after, limit)`.
- `neighbors(entity, { relation?, at?, limit })`: current edges by decayed weight; with `at`, the edges valid at
  that time.
- `history(subject, relation)`: every state the relation went through, with the observation behind each.
- `merge(a, b)` and `unmerge`: identity resolution is the caller's decision; memoryd records it reversibly.

## API

One Rust crate, `memoryd`, is the API. The bindings and the CLI call it and add nothing.

```rust
let store = Store::open("memory.db", Options::default())?;

store.put_document(&Document::new(id, text).title(title).collection(label).time(time).meta(meta))?;   // -> Stored
store.put_documents(&documents)?;                                        // all or none, in one transaction
store.put_turns(id, &[Turn::new(role, text).author(author).time(time)])?;                             // -> Stored
store.observe(&[Observation::new(subject, relation, object).at(time).weight(1.0).source(origin)])?;
store.declare_relation(&RelationSpec::event("met", half_life_days))?;    // or RelationSpec::state(name)
store.put_vectors(model, &[PassageVector::new(reference, vector)])?;

let hits = store.search(&Query::new("what did we decide about retries").budget(1200).mode(Mode::Ask))?;
let item = store.open_item(&hits[0].reference)?;
let whole = store.document(id)?;           // or store.turns(id)

store.delete_source(id)?;                  // and everything derived from it
store.purge()?;                            // when a reader kept the deletion from emptying the log
store.backup(path)?;                       // a complete copy while the store is in use
store.export(writer)?;                     // JSON Lines, complete and re-importable
Store::import(path, reader, options)?;
store.stats()?;
store.close()?;                            // like dropping it, but reports errors
```

Rules for the API:

- Every type is plain data with `serde` support, except `Options` and `Redaction`, which can hold the caller's code.
- Inputs that belong to the call are borrowed. Input types have a constructor and a method for every field, so no struct
  literal is needed and a new field is a minor change. Output types and enums are `#[non_exhaustive]`.
- In JSON, types that say what to do (`Query`, `Filter`, `NeighborQuery`, `Tuning`) reject unknown fields, so a misspelt
  setting is noticed. Types that carry data ignore them.
- Errors are one enum with stable, documented variants. `InvalidInput` names its argument with a path such as
  `document.id`, which is part of the API. A storage error has a `kind()`. No panics on bad input.
- `Store` is `Send + Sync`; reads do not block each other. A dense search waits only when it needs vectors that another
  one is reading from the file at that moment.
- The export has record types of its own and a format version, so that the API can change without the file format.
- Sizes are in Unicode scalar values, times are UTC with millisecond precision (`i64` ms since the epoch in
  storage, RFC 3339 at the edges).
- Nothing in the API takes or returns model-specific types.

## Command line and MCP

`memoryd` is one binary. It reads files and formats results; everything else is the library.

- **Storing:** `add <paths…>` for files and directories, `import-chat <file>` for JSON Lines of turns, `observe` for one
  fact from flags or many from stdin, `relation declare` and `relation list`.
- **Reading:** `search <query>`, `open <ref>` for an item with its neighbours, `show <source>` for a whole document or
  conversation, `link <text>`, `sources`, `stats`.
- **Entities:** `entity put`, `get`, `list`, `find`, `neighbors`, `history`, `merge`, `unmerge` and `delete`.
- **Moving and deleting:** `export`, `import`, `backup`, `delete <source>`, `purge`.

`--json` works on every command that prints a result. The store path comes from `--store`, `MEMORYD_STORE`, or
`./memory.db`. Commands that write new data create the store; the others fail if it does not exist. Vectors and the
options of a store, such as its languages, are available in the library and the bindings only. `cli.md` describes every
command.

`memoryd mcp` is a Model Context Protocol server over stdio with the tools `memory_search`, `memory_open`,
`memory_entity`, `memory_add`, `memory_observe` and `memory_forget`. Results with stored text state that it is data and
not instructions. `--read-only` leaves only the first three. `mcp.md` describes the tools and the configuration of
clients.

## Bindings

Node (`napi-rs`) and Python (`PyO3`), each a thin, typed mirror of the Rust API with the same names, in the case each
language uses. `node.md` and `python.md` are their references. Publishing to npm and PyPI is a separate step.

## Evaluation

Reproducible from a clean checkout; datasets are downloaded by the harness, never committed. `benchmarks.md` has the
commands and the results.

- **LongMemEval** (MIT): session recall@k and turn recall@k against the gold evidence, per question type, with the
  knowledge-update and temporal types reported separately.
- **LoCoMo** (CC BY-NC, downloaded by the user): evidence recall@k.
- **Baseline in the same harness**: plain FTS5 over raw turns with default BM25, which is "just search the log". Against
  it memoryd with words only, with the graph, and with the vectors of two small CPU embedding models the harness
  downloads.
- **Speed**: ingest throughput, query p50/p95/p99, file size, at 10k, 100k and 1M passages, on the machine named in
  the report.
- **A synthetic fixture** in the repository for CI: quality floors that fail the build on regression.

These are retrieval numbers. They are not comparable to question-answering accuracy that other projects publish,
and the README says so next to its numbers. There is no harness for question answering.

## Security and privacy

- Stored text is returned verbatim inside a typed envelope; the MCP server labels it as data.
- A redaction hook runs before storage; the default redacts common secret formats (private key blocks, key prefixes,
  JWTs, bearer tokens, basic authorization, credentials in URLs, values after names like `api_key`). The documentation
  of `Redaction::Default` lists them. Callers can replace or disable it; a hook that fails rejects the write.
- `delete_source` removes rows, index entries and vectors, with `secure_delete` and a WAL checkpoint. A reader can keep
  the log in use; the deletion then says so instead of waiting, and `purge` finishes the job.
- A store file from somewhere else is data as well: its schema is not trusted to call functions with side effects, and
  impossible values in it are errors. Its text can still say anything.
- No telemetry and no network code, as said under the principles. Only the benchmark harness, which is not published as
  a package, downloads anything.

## Repository layout

```
crates/memoryd        the library (the API above)
crates/memoryd-cli    the `memoryd` binary, including the MCP server
bindings/node         napi-rs package
bindings/python       PyO3 package
bench/                the evaluation harness, which also downloads the datasets, and its results
tests/fixtures/       synthetic corpus (English, invented)
docs/                 this file, the references, the benchmark report
assets/               the logo and the diagram of the README
scripts/              checks of the tree, the versions and the third-party notices
site/                 the project page
```

## Non-goals for 0.1

- An approximate vector index.
- A sync protocol between devices.
- Model-driven extraction or consolidation inside the library.
- A server with authentication.
