# memoryd design

This document is the specification the first release is built from. It states what memoryd is, the decisions
behind it and the evidence for each. Where a decision rests on a measurement we have not made yet, it says so and
names the benchmark that will settle it.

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

The field has two camps. Systems that extract facts with a model at write time are costly, lose information and
have proven hard to reproduce. The opposite camp searches raw logs with plain full-text search and has been winning
independent comparisons in 2026. memoryd takes the second camp's foundation (verbatim text, lexical search first)
and adds what raw logs lack: a graph that carries time and provenance, bounded recall, and real deletion.

Consequences we accept:

- The graph is filled by the caller (an agent that states a fact, an importer that knows the structure of its
  source) or by an optional pass the caller runs. memoryd does not invent entities from prose.
- Dense retrieval is optional. The caller supplies vectors through a trait; without them everything works.
- If the graph and the dense channel do not beat plain FTS5 over raw text on the public benchmarks, the README
  says so.

## Principles

1. **One file.** A store is one SQLite database in WAL mode. Copy it, back it up, delete it.
2. **Writes are deterministic and cannot fail silently.** The same input gives the same rows. Every write returns
   what it stored or an error.
3. **Everything has a source.** A passage, a turn and an observation each carry the id of the source they came
   from. Deleting a source removes everything derived from it.
4. **Recall is bounded.** Every search takes a budget and returns at most that much text. A search that finds
   nothing good enough returns nothing.
5. **Stored text is untrusted.** memoryd returns it as data with its origin. It never executes, follows or
   interprets it.
6. **No network.** The core has no network code.

## Data model

A **store** is a file. A store has **sources**; a source has a `kind` (`document` or `conversation`), a stable
caller-chosen `id`, optional `title`, `collection` (a free label for filtering, for example a project), `created`
and `updated` times, and free `meta` (JSON).

- A document source is split into **passages** at headings and blocks, packed to a target size.
- A conversation source holds **turns**: `role` (`user`, `assistant`, `tool`, `system` or a caller string),
  `author` (free string, optional), `time`, `text`. Turns are split into passages the same way when long.
- **Entities** have a `kind` (free string), a display `name`, `aliases`, and `attrs` (JSON).
- **Observations** are the only way facts enter the graph: `(subject, relation, object, at, weight, source?)`.
  The object is an entity or a literal value.
- **Relations** are declared once per store with their semantics: `event` (each observation counts, the edge's
  weight decays with a half-life) or `state` (a newer observation for the same subject closes the older one by
  setting `valid_to`; nothing is deleted). Undeclared relations default to `event` with a one-year half-life.
- **Edges** are derived from observations and kept incrementally: count, decayed weight, first and last seen,
  `valid_from`, `valid_to`.

References are stable strings: `doc:<source>#<n>`, `turn:<source>#<n>`, `entity:<id>`. A reference that no longer
resolves returns `NotFound`, never a different item.

Isolation between tenants or privacy levels is by file: open a different store. Within a store `collection`
filters. This keeps term statistics from leaking between scopes and makes deletion of a scope the deletion of a
file.

## Storage

- SQLite through `rusqlite` with the bundled build, so the FTS5 version is ours on every platform.
- WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `secure_delete=ON`. One writer, many readers, across processes.
- Text index: FTS5 with columns `title`, `heading`, `body`, `exact`; tokenizer `unicode61 remove_diacritics 2`.
  `exact` holds identifiers unsplit (paths, symbols, version numbers, error codes) so `parse_config` or
  `E0502` match as typed.
- Text is stored once. The FTS table is an external-content index over the passages table.
- Vectors, when the caller provides them: one `f32` little-endian blob per passage in a side table, with model
  name and dimension recorded per store. Search is an exact scan with SIMD-friendly loops, parallel over chunks.
  This is deliberate: embedded vector indexes for SQLite are pre-1.0 as of this writing, and an exact scan is
  fast enough far beyond the size of an agent's memory. The scan sits behind an internal trait so an index can
  replace it. We publish the size at which it stops being fast enough.
- A `meta` table records the schema version. Migrations are forward-only SQL steps run inside a transaction;
  opening a file from a newer version fails with a clear error.

## Text analysis

- Lowercase, Unicode NFKD fold, diacritics removed by the tokenizer.
- Stemming through Snowball (`rust-stemmers`) for the store's configured languages; default English. Query terms
  are stemmed and matched as prefixes of the indexed stem; identifiers go to `exact` unstemmed.
- Stop words per language from a small built-in list; a query that consists only of stop words is searched as
  typed.
- Query terms that occur in more than a quarter of all passages are dropped while a rarer term remains.

## Retrieval

`search` runs up to four channels and fuses them:

1. **Lexical**: BM25 over the FTS index with column weights.
2. **Dense** (if the store has vectors and the caller passes a query vector): cosine similarity.
3. **Graph**: entities named in the query are linked through aliases without a model; passages that are sources
   of their strongest current observations are candidates, and the entities themselves are returned as hits.
4. **Recency**: the most recently updated sources, as a weak prior and, on request, as separate rows.

Fusion is reciprocal rank fusion by default (`k = 60`), the documented zero-shot default; a weighted sum is
available for callers who tune. After fusion:

- An **evidence gate**: a lexical score normalised by the collection's IDF so one threshold holds across stores of
  different size. Below the gate a hit is dropped. `Mode::Inject` (unasked context) uses a strict gate;
  `Mode::Ask` (the agent asked) a lenient one.
- **Diversity**: at most `per_source` hits per source (default 2), adjacent passages merged.
- **Budget**: hits are packed into `budget` Unicode scalar values; the last hit is cut at a sentence end.
- Each hit carries its reference, source, title, time, author or role, the channels that found it and its scores.

`open(reference)` returns the item with its neighbours (the turn before and after, the surrounding passages).

Filters: `kinds`, `collections`, `after`, `before`, `exclude_sources`.

The constants above (column weights, gates, sizes) start from values measured in the system memoryd grew out of
and are re-tuned on the public benchmarks below before release; the release notes record the final values and
the runs behind them.

## Graph queries

- `link(text)`: entity mentions in a text, without a model.
- `entity(id)`, `find_entities(query)`.
- `neighbors(entity, { relation?, at?, limit })`: current edges by decayed weight; with `at`, the edges valid at
  that time.
- `history(subject, relation)`: every state the relation went through, with the observation behind each.
- `merge(a, b)` and `unmerge`: identity resolution is the caller's decision; memoryd records it reversibly.

## API

One Rust crate, `memoryd`, is the API. The bindings and the CLI call it and add nothing.

```rust
let store = Store::open("memory.db", Options::default())?;

store.put_document(Document { id, title, text, collection, time, meta })?;      // -> Stored
store.put_turns(ConversationId, &[Turn { role, author, time, text }])?;         // -> Stored
store.observe(&[Observation { subject, relation, object, at, weight, source }])?;
store.declare_relation(RelationSpec { name, kind: State | Event, half_life })?;
store.put_vectors(model, &[(Ref, &[f32])])?;

let hits = store.search(Query::new("what did we decide about retries").budget(1200).mode(Mode::Ask))?;
let item = store.open(&hits[0].reference)?;

store.delete_source(id)?;      // and everything derived from it
store.export(writer)?;         // JSON Lines, complete and re-importable
Store::import(path, reader)?;
store.stats()?;
```

Rules for the API:

- Every type is plain data with `serde` support. No builder is required for the common case.
- Errors are one enum with stable, documented variants. No panics on bad input.
- `Store` is `Send + Sync`; reads do not block each other.
- Sizes are in Unicode scalar values, times are UTC with millisecond precision (`i64` ms since the epoch in
  storage, RFC 3339 at the edges).
- Nothing in the API takes or returns model-specific types.

## Command line and MCP

`memoryd` is one binary:

- `memoryd add <files…>`, `memoryd import-chat <file>` (JSON Lines of turns), `memoryd search <query>`,
  `memoryd open <ref>`, `memoryd observe`, `memoryd entity`, `memoryd export`, `memoryd import`,
  `memoryd delete`, `memoryd stats`. `--json` on every command. The store path comes from `--store`,
  `MEMORYD_STORE`, or `./memory.db`.
- `memoryd mcp`: a Model Context Protocol server over stdio with the tools `memory_search`, `memory_open`,
  `memory_add`, `memory_observe`, `memory_entity`, `memory_forget`. Tool results state that the content is stored
  data, not instructions. `--read-only` removes the writing tools.

## Bindings

Node (`napi-rs`) and Python (`PyO3`), each a thin, typed mirror of the Rust API with the same names. They ship
after the Rust API is stable in this release; publishing to npm and PyPI is a separate step.

## Evaluation

Reproducible from a clean checkout with one command each; datasets are downloaded by script, never committed.

- **LongMemEval** (MIT): session recall@k and turn recall@k against the gold evidence, per question type, with the
  knowledge-update and temporal types reported separately.
- **LoCoMo** (CC BY-NC, downloaded by the user): evidence recall@k.
- **Baselines in the same harness**: plain FTS5 over raw turns with default BM25 (the "just search the log"
  baseline), memoryd lexical only, memoryd with graph, memoryd with dense (a small CPU embedding model the harness
  downloads).
- **Speed**: ingest throughput, query p50/p95, file size, at 10k, 100k and 1M passages, on the machine named in
  the report.
- **A synthetic fixture** in the repository for CI: quality floors that fail the build on regression.

These are retrieval numbers. They are not comparable to question-answering accuracy that other projects publish,
and the README says so next to every number. An optional QA harness with a fixed answer model and the official
judge exists for those who bring an API key; we publish its numbers only with the exact configuration.

## Security and privacy

- Stored text is returned verbatim inside a typed envelope; the MCP server labels it as data.
- A redaction hook runs before storage; the default redacts common secret formats (key prefixes, JWTs, bearer
  tokens, credentials in URLs). Callers can replace or disable it.
- `delete_source` removes rows, index entries and vectors, with `secure_delete` and a WAL checkpoint.
- No telemetry. No network code in the core.

## Repository layout

```
crates/memoryd        the library (the API above)
crates/memoryd-cli    the `memoryd` binary, including the MCP server
bindings/node         napi-rs package
bindings/python       PyO3 package
bench/                evaluation harness and dataset scripts
tests/fixtures/       synthetic corpus (English, invented)
docs/                 this file, the API guide, the benchmark report
site/                 the project page
```

## Non-goals for 0.1

- An approximate vector index.
- A sync protocol between devices.
- Model-driven extraction or consolidation inside the library.
- A server with authentication.
