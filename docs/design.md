# memoryd design

This document describes what memoryd is, the decisions behind it and the evidence for each. Where no measurement
supports a decision, it says so. `decisions.md` has the alternatives and the details, `benchmarks.md` the measurements.

## What it is

memoryd is long-term memory for AI agents in one local file. It stores three kinds of things and searches them
together:

- **Documents**: notes, wiki pages, any Markdown or plain text, split into passages.
- **Conversations**: turns of earlier sessions, kept word for word apart from redacted secrets.
- **A temporal knowledge graph**: entities and relations, each backed by observations that name their source and
  time, with validity intervals and decay.

It is a library with a small API, a command line tool and an MCP server. Nothing runs in the cloud, no model is needed,
and there is no separate vector database. Who wants search by meaning brings vectors, or builds the command line tool
with small models that run on the same machine.

## What it is not

- Not an agent runtime. It does not decide what to remember; the caller does.
- Not an extraction pipeline. It never rewrites what you store. Apart from the redaction of secrets, raw text is the
  source of truth, and every derived fact points back to it.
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
- Dense retrieval is optional. The caller supplies vectors as plain numbers, or a model behind a small trait; without
  them everything works, but a question that shares no word with the stored text finds nothing.
- Where a channel does not beat plain FTS5 over raw text on the public benchmarks, the README says so. The graph adds
  little there, see `benchmarks.md`.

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
6. **No network.** The library, the command line tool as it is built by default, and the bindings have no network code.
   The MCP server speaks over stdin and stdout, and the runtime of its SDK is built without socket support. A test looks
   at what is compiled in, and `cargo deny` refuses the crates that would bring an asynchronous network stack back. The
   feature `models` of the command line tool is the exception: it can download a model, once, and only in the command
   that says so.

## Data model

A **store** is a file. A store has **sources**; a source has a `kind` (`document` or `conversation`), a stable
caller-chosen `id`, optional `title`, `collection` (a free label for filtering, for example a project), `created`
and `updated` times, and free `metadata` (JSON).

- A document source is split into **passages** at headings and blocks, to a target size. Which blocks end up together
  is decided by their content and not by their distance from the start, so an edit changes the passages around it and
  leaves the references, vectors and facts of the others alone.
- A conversation source holds **turns**: `role` (`user`, `assistant`, `tool`, `system` or a caller string),
  `author` (free string, optional), `time`, `text`, free `metadata`, and optionally a `key`, the id the caller has for
  it. Turns are split into passages the same way when
  long. A single turn can be deleted; a document is stored and deleted as a whole.
- **Hints** are text of the caller for a passage, a turn or a source: synonyms, keywords, questions it answers. They are
  searched and never returned.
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

Isolation between tenants or privacy levels is by file: open a different store. This keeps term statistics from leaking
between scopes and makes deletion of a scope the deletion of a file. `Federation` searches several files as one and
keeps their numbers apart unless the caller wants them shared; what a result still tells is at `Statistics::Separate`.
Within a store `collection` filters, by name or by prefix, where `/` separates the levels.

## Storage

- SQLite through `rusqlite` with the bundled build, so the FTS5 version is ours on every platform.
- WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `secure_delete=ON`. One writer, many readers, across processes.
- **One SQLite per process.** Within a process a store must only be opened through this library. A second copy of
  SQLite, such as the `sqlite3` module of Python or `node:sqlite`, cancels the POSIX locks of the first when it closes
  the same file, and the store can be corrupted. So does code that opens and closes the file itself, for example to copy
  it. This is documented behaviour of SQLite: [How To Corrupt An SQLite Database
  File](https://www.sqlite.org/howtocorrupt.html#multiple_copies_of_sqlite_linked_into_the_same_application). Other
  processes may read the file with any SQLite.
- On Unix new files are created with mode 0600: stores, backups, and the exports of the command line tool and of the
  Node.js package. The library itself and the Python package write an export to a writer of the caller. On Windows they
  get the permissions of their folder.
- Text index: FTS5 with columns `title`, `heading`, `body`, `exact`, `author`, `hints`, `ends`; tokenizer
  `unicode61 remove_diacritics 2 tokenchars '_-./\:@#+~$%=&'`. The additional token characters keep identifiers whole:
  `exact` holds them unsplit (paths, symbols, version numbers, error codes), so `parse_config` or `E0502` match as
  typed.
- `ends` has the long words of passages in languages that write compounds as one word, as they are written and with
  their letters reversed. It and `hints` do not count for the length of a passage.
- A table `words` has the words that can be a part of a compound, in a store with such a language. It is where the other
  part of a longer word is looked up.
- An index for typeahead, with words as they are written, exists only in a store that has asked for it.
- Text is stored once. The FTS table is an external-content index over a view of the passages.
- Vectors, when the caller provides them: one `f32` little-endian blob per passage in a side table, with model name,
  dimension and the similarity that means something for this model recorded per store. Search is an exact scan with
  SIMD-friendly loops, parallel over chunks. Embedded vector indexes for SQLite are pre-1.0 (December 2026), and an
  exact scan of a million vectors with 384 dimensions has a median of 12 ms on the machine of `benchmarks.md`. The scan
  sits behind an internal trait so an index can replace it.
- A `meta` table records the schema version, the languages, the passage sizes and which text analysis wrote the index. A
  build with another analysis, for example with newer Unicode tables, builds the index again before it writes.
  Migrations are forward-only SQL steps run inside a transaction; opening a file from a newer version fails with a clear
  error.

## Text analysis

- Lowercase, Unicode NFKD fold, accents of Latin and Greek letters removed.
- Stemming through Snowball (`rust-stemmers`) in the language of the passage, or of a sentence that is clearly in
  another one. Stop words, letters and endings tell it. Words of the index carry their language, so a stem of one is
  never taken for that of another, and a query looks for each word in all languages of the store. Without a stemmer a
  word also finds others that differ in its last two letters. A query term finds its stem and, from six characters on,
  longer words that start with it. Those count half. Identifiers go to `exact` unstemmed.
- A turn that says `last week` or `two months ago` means days, counted from its own time. The index gets their dates as
  words, so that "May 2026" finds "repainted the hull last week" said on the 20th. Only what has one meaning is
  resolved: `next Friday` said on a Monday, `the last week` and `in two weeks` are left alone. The stored text is not
  changed.
- In languages that write compounds as one word, a word also finds the compounds it is the first or the last part of, if
  the other part is a word of the store or of the query. A compound of the query is found as two words.
- In a store with German a query is looked up with `ü` and with `ue`, whichever it was typed with.
- Stop words per language from a small built-in list; a query that consists only of stop words is searched by their
  stems.
- Query terms that occur in more than a quarter of all passages are no evidence while a rarer term remains. They still
  help with the order when they have at most 2,000 matches; beyond that they are dropped.

## Retrieval

`search` runs up to three channels, fuses them, applies two weak preferences, and looks beside the hits:

1. **Lexical**: BM25 over the FTS index with column weights. The author of a turn is searched too, but the name alone is
   no evidence for the turn. A long turn is one text in several pieces: it gets the score of the whole turn, with the
   words of all pieces and their length, and the pieces with the words are returned.
2. **Dense** (if the store has vectors and the caller passes a query vector): cosine similarity. The nearest passages
   are candidates of their own, whether or not they share a word with the query.
3. **Graph**: entities named in the query are linked through aliases without a model. Their current facts count when the
   query names more of them than the entity: the entity at the other end, or a word of the relation or the object. The
   passages these facts were found in are candidates, and the entities are hits with these facts as text. When the
   query is nothing but names, every fact about them counts.
4. **Recency**: the most recently updated sources, as a weak prior and, on request, as separate rows.
5. **Dates**: when the query names a time, as in `on 8 June 2026`, `in March` or `two weeks ago`, passages from these
   days are preferred, and those of the following weeks a little, because things are told later than they happen. Names
   of months and times counted from now are known in the ten languages. Nothing is left out for its date; that
   is what the filter is for.
6. **Neighbours**: the turns before and after a hit get a share of its score, half of it for a turn of 0 characters, a
   quarter for one of 200, and less for a longer one. A short answer such as "With a shrug." says little without
   its question and shares no word with it. In `Mode::Ask` such a turn becomes a hit even if no channel found it, unless
   the query sets a threshold of its own.

When the query names exactly one author of what was found, turns by other authors get 0.6 of their score: in a
conversation the same words are mostly about the one who says them.

The length of a passage counts less in a store of short messages than in one of long texts: 20 words are added to every
length before lengths are compared.

Fusion is a weighted sum of relative scores: BM25 relative to the best passage, and how far a similarity is above the
average of everything searched, relative to the nearest passage. So the scale of the embedding model does not matter.
Words and vectors have the same weight. Reciprocal rank fusion is available as `Fusion::rrf()`; `decisions.md` says when
it is the better choice. An entity comes before the passages when the query asks for nothing else, and after them
otherwise. After fusion:

- **Gates**, described below. What passes none of them is dropped.
- **Reranking**, if the caller supplies a model for it: the first passages in the order of its scores, the rest behind
  them.
- **Diversity**: at most `per_source` passages per source (default 8), adjacent passages merged.
- **Budget**: hits are packed into `budget` Unicode scalar values (default 4000), as many as fit unless the caller sets
  a `limit`. The budget is spent in the order of the ranking: a passage that continues an earlier hit joins it in its
  own turn. The last hit is cut at a sentence end when it does not fit. Without a budget nothing is cut.
- Each hit carries its reference, source, title, time, author or role, the channels that found it and its scores.

What to embed is part of the design: `pending_vectors` hands out the text with the author of a turn in front, or the
title and the headings of a document (`text_to_embed`). A question names people and a turn says "I", so a vector of the
bare text misses it.

### What is good enough

BM25 orders passages well, but its value says nothing about whether the best passage is any good: it falls with the
length of a passage compared with the others in the store, and the weight of a word relative to the rarest possible word
falls with the size of the store. So the gate has a measure of its own, **evidence**:

```text
idf(t)      = ln(1 + (N - df(t) + 0.5) / (df(t) + 0.5)),  N = max(passages, 1000)
evidence(p) = sum of idf(t) over the query terms p contains
              / max(sum of idf(t) over the 6 heaviest query terms, idf of a term in a quarter of all passages)
```

- A passage contains a term or it does not. Neither how often nor in how long a text matters. A longer word that only
  starts with the stem counts half, and a term does not count that only the name of the author has.
- It is a share of what the query asks for, from 0 to 1. A query of one term gives 1 for every passage with it, in a
  store of a hundred passages and in one of a million, unless the term is in more than a quarter of them.
- A small store is treated as part of a larger one. In a new store about one person their name is in every memory; it is
  still something to go by when a question has nothing else that is known.
- A term that occurs nowhere counts below the line like one that occurs once. A question mostly about things the store
  has never heard of is not answered by the one word it knows.
- Only the heaviest terms count below the line, so a pasted page does not have to be matched in full.
- A word in more than a quarter of the passages gives less the more common it is, down to nothing for one that is
  everywhere.

`Mode::Ask` (the agent asked) wants an evidence of 0.15. `Mode::Inject` (unasked context) wants 0.75, because text
nobody asked for costs more when it is wrong than when it is missing. A passage of at most 60 words with two terms of
the query needs 0.6: a long text has some of the words of any question by chance, a short one hardly. It can also ask
for a number of different terms (`Tuning::inject_min_terms`), which is 1 by default.

The other channels have gates of their own. In `Mode::Ask` the nearest vectors are always good enough: who asked can
judge a poor hit but not a missing one, and the best come first anyway. In `Mode::Inject` a vector alone is enough only
from a similarity that somebody has set: in the query, in the options, or once for the store with `set_min_similarity`.
How similar unrelated texts are differs so much between embedding models that no default would hold. Without it a vector
takes part in the order and brings nothing up. A passage from the graph channel has passed its gate with the fact that
supports it; for injection it also needs the evidence `Mode::Ask` wants.

**Finding the threshold of a model.** The scale belongs to the model, so this is done once for each:

1. Take a store with real content and its vectors, and at least a hundred questions about something else, for example
   questions meant for another store.
2. Search each of them with `limit(1)` and only the channel `dense`, and note `scores.similarity` of the hit.
3. Take the value that 95% of them stay below, and record it with `set_min_similarity`.
4. Search the same questions with `Mode::Inject`. At least 95% should return nothing, for every kind of content the
   store is meant for. If not, raise the value.

The models of the command line tool come with theirs: 0.72 for `english`, 0.875 for `multilingual`, 0.52 for `compact`
and 0.53 for `static`. The first two are the lowest of the values tried that kept 95% of the unrelated questions silent
on both benchmarks in version 0.1. Since then a short passage needs less to be injected. With any of the last three 92
to 94% stay silent on LongMemEval and 99% on LoCoMo, a little less than step 4 asks for. `decisions.md` has what they do
on short notes in other languages, where a lower one is better for `multilingual`.

### How sure a hit is

Each passage has a `confidence` up to 0.5, a function of its evidence and, where the store has a threshold,
of its similarity. It was fitted on the development halves of the two benchmarks, and each fit also describes the other
benchmark: of the hits with a confidence between 0.1 and 0.2, 16 to 20% held what was asked for, of those between 0.2
and 0.4, 29 to 58%. Above one half it promised more than it kept, so it ends there. A turn of somebody else than the
one author the query names has a lower one.

The highest confidence of a result says how well the store knows the subject. The table has the share of questions whose
result stays below a value, with vectors, on the development halves:

| highest confidence below | LongMemEval: answerable / unanswerable / unrelated | LoCoMo: answerable / adversarial / unrelated |
|---:|---|---|
| 0.05 | 0.05 / 0.20 / 0.62 | 0.12 / 0.30 / 0.94 |
| 0.10 | 0.18 / 0.47 / 0.86 | 0.31 / 0.55 / 0.99 |
| 0.20 | 0.38 / 0.80 / 0.95 | 0.56 / 0.81 / 1.00 |

It tells questions about something else apart. It helps less with questions that are nearly about something in the
store, such as the adversarial ones of LoCoMo, which attribute what was said to the wrong person: these find the
passage they mean, and often only a reader can notice. So nothing is dropped for a low confidence unless the query sets
`min_confidence`. `Context` has the highest confidence of its hits, for a caller who wants to say "nothing reliable
found".

`min_confidence` is for a caller who prefers no text to text beside the point. It also loses answers. The table has the
share of the evidence in 4000 characters, and for the adversarial questions how often the text has the turn that
misleads:

| `min_confidence` | LongMemEval, vectors / words | LoCoMo, vectors / words | adversarial, vectors / words |
|---:|---|---|---|
| none | 0.841 / 0.783 | 0.844 / 0.779 | 0.80 / 0.86 |
| 0.005 | 0.841 / 0.783 | 0.836 / 0.721 | 0.72 / 0.67 |
| 0.01 | 0.837 / 0.783 | 0.804 / 0.714 | 0.58 / 0.56 |
| 0.02 | 0.819 / 0.770 | 0.719 / 0.667 | 0.44 / 0.41 |
| 0.05 | 0.724 / 0.641 | 0.568 / 0.503 | 0.22 / 0.25 |

With vectors 0.01 is a good first value. `Mode::Inject` is stricter than all of these: it keeps 0.32 of the evidence on
LoCoMo and has the misleading turn in 0.22 of the cases.

### What a model gets to read

`Store::context` searches and returns one text for a prompt, and `Store::render` makes one of any hits. It is the same
text the MCP server returns:

```text
## Coffee, Wednesday, 2026-05-20
Olin: Is that a new boat?
Mira: Repainted the hull last week [2026-05-11 to 2026-05-19].
```

The hits stand below the conversation and the day, or the document, they come from, the oldest first. Each turn has its
speaker, turns that do not follow each other are separated by a line with `…`, and the days that words like `last week`
mean stand behind them in brackets. The budget holds for all of it. Hits are chosen in the order of the search, so the
best are in the text however old they are.

`open_item(reference)` returns the item with its neighbours (the turn before and after, the surrounding passages).

Filters: `kinds`, `collections`, `collection_prefixes`, `metadata`, `after`, `before`, `exclude_sources`. They are
worked out before the search. Collections and their prefixes are looked up in an index. Metadata is compared one by one
for the sources the other filters let through: equality of top-level keys, where a turn is judged by its own metadata
first and then by that of its conversation.

**What is tuned and what is not.** The defaults were chosen on the development halves of the benchmarks below;
`docs/benchmarks.md` and `decisions.md` have the values that were tried. The weights of titles and headings are starting
values that no measurement supports or contradicts, because neither benchmark has any. `Tuning` stays experimental and
is not covered by the promise of semantic versioning.

### While somebody types

`Mode::Typeahead` is another kind of search: every word of the query is the start of one, and a hit has them all. A
title that is just what was typed comes first, then other titles, then passages, those with more of the words in full
before the others and newer ones before older ones. It reads an index of its own, looks at the matches of each kind that
were stored last, and uses neither stems nor hints, vectors, channels or thresholds.

### Several stores

`Federation` runs the same search over several open stores and returns one list, in which each hit names its store.
Every store is ranked by its own numbers and keeps its own order. The lists are merged by how well the best passage of
each matches, in a number that means the same in every store. Limit and budget count for the whole result. With
`Statistics::Shared` the stores are ranked as if they were one; the order then tells how common a word is in each of
them, so this is only for stores that every reader of the result may read.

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

store.put_document(&Document::new(id, text).title(title).collection(label).time(time).metadata(json))?;  // -> Stored
store.put_documents(&documents)?;                                        // all or none, in one transaction
store.put_turns(id, &[Turn::new(role, text).author(author).time(time)])?;                             // -> Stored
store.observe(&[Observation::new(subject, relation, object).at(time).weight(1.0).source(origin)])?;
store.declare_relation(&RelationSpec::event("met", half_life_days))?;    // or RelationSpec::state(name)
store.replace_turns(id, &turns)?;                                       // for a log that was edited elsewhere
store.put_hints(&[Hint::new(Origin::Item(reference), "synonyms, questions it answers")])?;
store.put_vectors(model, &[PassageVector::new(reference, vector)])?;
store.embed_pending(&embedder)?;                                         // or let a model of yours do it
store.set_min_similarity(Some(0.72))?;                                   // what similar means for this model
let worker = EmbeddingWorker::start(store, embedder, WorkerOptions::default());  // or in the background, from an Arc

let hits = store.search("what did we decide about retries")?;            // or a Query
let hits = store.search(Query::new(question).vector(vector).budget(1200).mode(Mode::Ask))?;
let hits = store.search_reranked(question, &reranker, 50)?;
let hits = Federation::new().store("mine", &a).store("ours", &b).search(question)?;
let prompt = store.context(question)?.text;                              // or store.render(hits, &Rendering::default())?
let item = store.open_item(&hits[0].reference)?;
let whole = store.document(id)?;           // or store.turns(id), or store.turn(id, key) for one of them

store.delete_source(id)?;                  // and everything derived from it
store.delete_turn(&reference)?;            // likewise for a single turn
store.delete_observation(&observation)?;   // one of those `history` returns
store.purge()?;                            // when a reader kept the deletion from emptying the log
store.backup(path)?;                       // a complete copy while the store is in use
store.export(writer)?;                     // JSON Lines, complete and re-importable
Store::import(path, reader, options)?;
store.stats()?;
store.close()?;                            // like dropping it, but reports errors; later calls fail
```

Rules for the API:

- Every type is plain data with `serde` support, except `Options` and `Redaction`, which can hold the caller's code. The
  traits `Embedder` and `Reranker` are the caller's code too, and only ever arguments of a call.
- Inputs that belong to the call are borrowed. Input types have a constructor and a method for every field, so no struct
  literal is needed and a new field is a minor change. Output types and enums are `#[non_exhaustive]`.
- In JSON, types that say what to do (`Query`, `Filter`, `NeighborQuery`, `Tuning`) reject unknown fields, so a misspelt
  setting is noticed. Types that carry data ignore them.
- Errors are one enum with stable, documented variants. `InvalidInput` names its argument with a path such as
  `document.id`, which is part of the API. A storage error has a `kind()`. No panics on bad input.
- `Store` is `Send + Sync`; reads do not block each other. `close` takes a shared reference, waits until the
  calls that are running have ended with their real results, and lets later ones fail with `Error::Closed`. A dense
  search waits only when it needs vectors that another one is reading from the file at that moment.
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
`./memory.db`. Commands that write new data create the store; the others fail if it does not exist. `cli.md` describes
every command.

A build with the feature `models` adds `models download`, `embed` and `search --rerank`. Once a multilingual model was
downloaded, stores get vectors of it. The crate `memoryd-models` has
the models: one for English, three for many languages, and a reranker, all with eight-bit weights and run on the CPU by
a runtime written in Rust.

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

These are retrieval numbers. They are not comparable to question-answering accuracy that other projects publish.
Answers are measured separately: `docs/comparison.md` puts memoryd and other memory systems before the same answering
model and the same judge, with the same amount of context.

## Security and privacy

- Stored text is returned verbatim inside a typed envelope; the MCP server labels it as data.
- A redaction hook runs before storage and before the write lock is taken, so it can use the store itself. The default
  redacts common secret formats (private key blocks, key prefixes, JWTs, bearer tokens, basic authorization, credentials
  in URLs, values after names like `api_key`). The documentation of `Redaction::Default` lists them. Callers can replace
  or disable it; a hook that fails rejects the write.
- `delete_source` and `delete_turn` remove rows, index entries and vectors, with `secure_delete` and a WAL checkpoint. A
  reader can keep the log in use; the deletion then says so instead of waiting, and `purge` finishes the job.
- A store file from somewhere else is data as well: its schema is not trusted to call functions with side effects, and
  impossible values in it are errors. Its text can still say anything.
- No telemetry, and no network code except what the principles say about the feature `models`. A downloaded model is
  compared with a checksum in the source before it is used. Besides that, only the benchmark harness, which is not
  published as a package, downloads anything.

## Repository layout

```
crates/memoryd        the library (the API above)
crates/memoryd-cli    the `memoryd` binary, including the MCP server
crates/memoryd-models local embedding models and a reranker, optional
bindings/node         napi-rs package
bindings/node-models  the models for Node.js, optional
bindings/python       PyO3 package
bindings/python-models the models for Python, optional
bench/                the evaluation harness, which also downloads the datasets, and its results
tests/fixtures/       synthetic corpora (invented; English, and notes in German, Spanish and French)
docs/                 this file, the references, the benchmark report
assets/               the logo and the diagram of the README
scripts/              checks of the tree, the versions and the third-party notices
site/                 the project page
```

## Non-goals for now

- An approximate vector index.
- A sync protocol between devices.
- Model-driven extraction or consolidation inside the library.
- A server with authentication.
