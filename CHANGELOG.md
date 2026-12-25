# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), with the exceptions the documentation of the crate names.

## [Unreleased]

### Before you upgrade

- **There is no way back.** Version 0.2.2 upgrades a store of an earlier version when it opens it, and builds its text
  index again. Earlier versions refuse the file afterwards, and cannot read an export, which has format version 4. Keep
  a copy, and stop the processes of earlier versions first.
- **A store set to English alone, the default until now, is searched in all languages afterwards.** `memoryd languages
  set en`, or `Store::set_languages`, restores that. Other settings stay as they are.

### Added

- **The language of every passage is told by itself**, with `Language::Automatic`, written `auto`, the new default. A
  list of languages is a restriction. `Stats::detected` and `memoryd languages show` have the number of passages in
  each. In languages without a stemmer a long word also finds others that differ in its last two letters.
- **One question in several phrasings**: `Query::phrasings` and `Phrasing`, `memoryd search --phrasing`, and `phrasings`
  of `memory_search` in the MCP server. Each is searched on its own, and the best match counts. `Hit::phrasing` says
  which one it was.
- `memoryd models download` without a name gets `compact`, for a hundred languages, and so do `download` and
  `LocalEmbedder` of the packages with models. `Model::DEFAULT` in Rust.

### Changed

- With a multilingual model on the machine, the command line tool and the MCP server give stores vectors without being
  asked. `--words-only`, or the variable `MEMORYD_WORDS_ONLY`, turns that off. `memoryd embed` no longer takes `english`
  unless it is named.
- `Query` has a new field. As the documentation of the crate says, a struct literal has to end with `..Query::new(…)`;
  one that lists every field no longer compiles.
- Storing English text takes 5 to 15% longer, for telling its language. Searches take as long as before.
- Stores with different languages can share their statistics in a `Federation`.
- With several languages chosen, a passage has the stems of its own language and not of all.

## [0.2.1] - 2026-12-25


What version 0.2 added to the library could not all be reached from the command line and the MCP server. The languages
of a store could not: every store they created was for English, unless it came from an export. A store made for German
text with them can be put right with `memoryd languages set de`. The format of the store and of the export is that of
0.2.0.

### Added

- **Languages in the command line and the MCP server.** `--languages`, or the variable `MEMORYD_LANGUAGES`, for every
  command that creates a store, `mcp` included. An existing store with other languages is an error with the option and a
  note with the variable, and is never changed by either. `memoryd languages` has `show`, `set`, which builds the text
  index again, and `list`.
- **Metadata**: `add --metadata KEY=VALUE`, and `conversation_metadata` in the lines of `import-chat`. In version 0.2.0
  one could filter by it and not store it for a document.
- `show <conversation> --key <KEY>` for one turn, and `hints show <REF>`.
- `--no-upgrade` for every command that opens a store.
- `--embed-hints`, or the variable `MEMORYD_EMBED_HINTS`, in builds with models.
- `mcp --model-idle <MINUTES>`, or `never`.
- `memory_add` of the MCP server takes `metadata`, `replace`, and `key` and `metadata` for each turn. With `hints` alone
  it attaches them to what is stored already.
- `Store::languages` and `Language::name` in the Rust library.

### Changed

- The MCP server makes vectors in the background, also for text that other processes store. A write returns sooner, and
  the new text is found by its words until its vector is there. When the server ends it waits up to 30 seconds for them.

### Fixed

- An MCP server that was running while another process changed the model of the store with `embed --replace` went on
  with the old model.

## [0.2.0] - 2026-12-25

### Before you upgrade

- **There is no way back.** Version 0.2 upgrades a store of version 0.1 when it opens it, also for a plain search, and
  builds its text index again. Version 0.1 refuses the file afterwards. Keep a copy, or an export made with version 0.1.
- **Version 0.1 cannot read an export of version 0.2,** which has format version 3 even when it uses nothing new.
  Version 0.2 reads the formats 1, 2 and 3.
- **Stop the processes of version 0.1 first.** One that stays open during the upgrade can still read, but every write
  fails with "no such function: memoryd_hints". Nothing is damaged.
- To look at an old store without upgrading it, open it with `Options::upgrade` switched off. It is then an error,
  `Error::NeedsUpgrade`, and the file stays as it is. `memoryd mcp --read-only` does this now.

[Coming from version 0.1](docs/migrating.md#version-01-of-memoryd) has the steps.

### Added

- **Hints**: text of the caller for a passage, a turn or a source that is searched and never shown. `Hint`,
  `PendingHint`, `Store::put_hints`, `delete_hints`, `hint` and `pending_hints`. With `Options::embed_hints` they are
  part of the text to embed too, and `PendingVector::hints` hands them out for that.
- **Several stores searched as one** with `Federation` and `Statistics`; `Hit::store` names the store of a hit. By
  default the order of a store's hits among each other, and their evidence, confidence and similarity, do not depend on
  the other stores; how many of them fit within limit, budget and `recent` does, and so does their fused score.
- **Typeahead**: `Mode::Typeahead`, with an index that `Store::set_typeahead` builds on request. It
  makes the file up to a third larger, and storing text takes 1.5 to 3.5 times as long.
- **An id of the caller for a turn**, `Turn::key`: `Store::turn` finds it, and storing it again replaces it in its
  place. `Store::replace_turns` brings a conversation in line with a log that was edited elsewhere. `Hit::key` and
  `Missing::Key` have it too.
- **Metadata on hits**, `Hit::source_metadata` and `turn_metadata`, when `Query::metadata` asks for it, and
  `Query::recent_collections` for the sources that `recent` adds first.
- **Vectors in the background** with `EmbeddingWorker`, `WorkerOptions` and `WorkerStatus`. `Embedder::min_similarity`
  names the similarity that is enough for a model.
- **The crate `memoryd-models`** with the local models, and optional packages with them for Node.js and Python. Two more
  multilingual models, `compact` and `static`. A model is let go after five idle minutes, and with the
  `ReleasingAllocator` of the crate, which the packages and the command line tool use, its memory goes back to the
  system.
- `Options::upgrade` and `Error::NeedsUpgrade`, see above.
- In the command line tool `hints`, `typeahead`, `search --also`, `--shared-statistics`, `--with-metadata` and
  `--recent-collection`, and `import-chat --replace`. In the MCP server `hints`, `recent_collections` and
  `with_metadata`.

### Changed

- **German, Dutch, Danish, Norwegian and Swedish** find a word in the compounds that start or end with it, `Vertrag` in
  `Mietvertrag`, when the other part is a word of the store or of the query too, and a compound of the query as its two
  words. A compound whose other part occurs nowhere on its own is not found that way, and two words that happen to make
  up another one are taken for it. Passages in other languages are not affected. Storing text costs more in such a
  store: 1.6 times the time and 11% more file with 100,000 turns of ordinary German, and 2.3 times and 44% when every
  fourth word is a compound. Searches take about as long as in version 0.1 with 100,000 turns, half of that with a
  million, and up to half a millisecond longer with 5,000. One case is slower: a single very common noun in ordinary
  German, 1.5 ms instead of 0.05 ms with 100,000 turns and 11.5 ms instead of 0.1 ms with a million, because version 0.1
  mostly found nothing for it.
- **A word of a text counts also when it is like the name of its author.** `baker` finds what Ann Baker says about a
  baker, and `Müll` what Jörg Müller says about it. The name alone still brings nothing up.
- **Umlauts typed as two letters** find the word in a store with German, `muell` and `Müll`, and the other way round.
- **The stop lists** other than the English one know many more function words.
- **`Mode::Inject`** wants less evidence of a passage of at most 60 words that has two words of the query. It brings up
  more that is wanted and a little more that is not. On the development halves some evidence comes up for 0.456 of the
  questions instead of 0.367 on LongMemEval and for 0.333 instead of 0.243 on LoCoMo. Of the unrelated questions 0.962
  instead of 0.983 and 0.994 instead of 1.000 still bring up nothing. With `Tuning::inject_gate_short` set to the value
  of `inject_gate` it is as before.
- **`Mode::Ask` in English** ranks as before. Hits with equal scores, or scores that differ by less than the old way of
  counting could tell, may come in another order.
- **Search is faster**, most of all for common words in large stores. A connection keeps up to 8 MiB of the file in
  memory instead of 2.
- **`Store::pending_vectors`** also lists passages that have a vector which is out of date: the author of a turn has
  changed, or with `Options::embed_hints` its hints.
- **The MCP server** lets go of a model that nobody has needed for five minutes. With `--read-only` it refuses a store
  that has to be upgraded.
- **The files of a downloaded model** are compared with their checksums whenever the model is loaded.

### Breaks a build

Four types that calls take have new fields: `Turn` (`key`), `Query` (`metadata`, `recent_collections`), `Options`
(`embed_hints`, `upgrade`) and `ColumnWeights` (`hints`). A program that names every field of one has to name the new
ones, or take them from somewhere:

```rust
let turn = Turn {
    author: Some("Mira".to_owned()),
    ..Turn::new("user", "The ferry leaves at nine.")
};
let query = Query {
    limit: Some(5),
    ..Query::default()
};
let options = Options {
    busy_timeout: Duration::from_secs(1),
    ..Options::default()
};
let weights = ColumnWeights {
    title: 3.0,
    ..ColumnWeights::default()
};
```

The documentation of the crate names them as types that can get fields. `Hit`, `PendingVector`, `Stored`, `Deleted` and
`Stats` and their JSON have new fields too, which break nothing in Rust.

### Experimental

- `Tuning` has the new fields `inject_gate_short`, `short_passage`, `min_part_chars` and `part_weight`, and
  `ColumnWeights` the field `hints`.

## [0.1.0] - 2026-12-24

The first version.

### Added

- **A store** in one local file with documents, conversations and a temporal knowledge graph.
  - Documents are split into passages at headings and blocks, and an edit keeps the references of unchanged passages.
  - Conversations keep every turn as it was said, with speaker, time and metadata. A growing log can be stored again.
  - Facts have a time, a weight and optionally a source. Relations are states, where a newer fact ends the older one, or
    events that fade with a half-life. Entities can be merged, and the merge taken back.
- **Hybrid search** over words, vectors and the graph, merged by a weighted sum of their scores.
  - Long turns are scored as a whole, and the turns beside a hit are returned with it.
  - Expressions such as "last week" are resolved without a model. A time and a speaker named in the question are
    preferences.
  - An evidence threshold with a lenient and a strict mode, a confidence for each hit, for which a query can set
    a least value, and a character budget.
  - Filters by kind, collection, prefix of a collection, metadata and time.
  - Stemming and stop words for ten languages.
- **A text for a prompt** from the hits, by conversation and day, with speakers and resolved dates.
- **Models of the caller**: an embedding model and a reranker behind small interfaces, or vectors as numbers.
- **Deletion** of a source, a single turn, a fact or an entity with everything derived from it, and `purge` for the
  write-ahead log.
- **Redaction** of common secret formats before text is stored, replaceable by a function of the caller.
- **Backup** while the store is in use, and export and import as JSON Lines.
- **The command line tool `memoryd`**, with JSON output. The feature `models`, which is off by default, adds local
  models for search by meaning in English or about a hundred languages, and a reranker.
- **An MCP server** over stdin and stdout, with a read-only mode and six tools: `memory_search`, `memory_open`,
  `memory_entity`, `memory_add`, `memory_observe` and `memory_forget`.
- **Packages** for Python 3.11 or later and Node.js 22 or later.
- **Interfaces of other libraries**: mem0 in Python and Node.js, a store for LangGraph, a retriever and a chat history
  for LangChain, a retriever for LlamaIndex, a session for the OpenAI Agents SDK, and Anthropic's memory tool.
- **A benchmark harness** for LongMemEval, LoCoMo and speed, adapters for other memory systems, and the results.

### Experimental

- `Tuning`, `PassageSizes` and `ColumnWeights` can change in any release.

[0.2.1]: https://github.com/nicolaswehmeyer/memoryd/releases/tag/v0.2.1
[0.2.0]: https://github.com/nicolaswehmeyer/memoryd/releases/tag/v0.2.0
[0.1.0]: https://github.com/nicolaswehmeyer/memoryd/releases/tag/v0.1.0
