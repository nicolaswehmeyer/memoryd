# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), with the exceptions the documentation of the crate names.

## [Unreleased]

For version 0.2.0. A store of version 0.1 is upgraded when it is opened, which builds its text index again; version 0.1
refuses it afterwards. An export has format version 3; versions 1 and 2 are still read.

### Added

- **Hints**: text of the caller for a passage, a turn or a source that is searched and never returned.
- **Several stores searched as one** with `Federation`. By default the order of a store's hits among each other, and their
  evidence and confidence, do not depend on the other stores; how many of them fit within limit, budget and `recent` does.
- **Typeahead**: `Mode::Typeahead` with an index that a store has on request.
- **An id of the caller for a turn**, `Turn::key`: `turn` finds it, and storing it again replaces it in its place.
  `replace_turns` brings a conversation in line with a log that was edited elsewhere.
- **Metadata on hits**, with `Query::metadata`, and `recent_collections` for the sources that `recent` adds.
- **Vectors in the background** with `EmbeddingWorker`. An `Embedder` can name the similarity that is enough for it.
- **The crate `memoryd-models`** with the local models, which lets go of a model after five idle minutes, and optional
  packages with them for Node.js and Python. Two more multilingual models, `compact` and `static`.
- In the command line tool `hints`, `typeahead`, `search --also`, `--shared-statistics`, `--with-metadata` and
  `--recent-collection`, and `import-chat --replace`. In the MCP server `hints`, `recent_collections` and `with_metadata`.

### Changed

- **Languages that write compounds as one word** find a word in the compounds it starts or ends, and a compound as two
  words. The stop lists other than the English one know many more function words.
- **`Mode::Inject`** wants less evidence of a short passage with several words of the query, so it brings up more.
- **Search is faster**, most of all for common words in large stores.
- `Deleted`, `Stats`, `Stored`, `Hit`, `PendingVector` and their JSON have new fields.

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
- **The command line tool `memoryd`**, with JSON output. The feature `models`, which is off by default, adds local models
  for search by meaning in English or about a hundred languages, and a reranker.
- **An MCP server** over stdin and stdout, with a read-only mode and six tools: `memory_search`, `memory_open`,
  `memory_entity`, `memory_add`, `memory_observe` and `memory_forget`.
- **Packages** for Python 3.11 or later and Node.js 22 or later.
- **Interfaces of other libraries**: mem0 in Python and Node.js, a store for LangGraph, a retriever and a chat history
  for LangChain, a retriever for LlamaIndex, a session for the OpenAI Agents SDK, and Anthropic's memory tool.
- **A benchmark harness** for LongMemEval, LoCoMo and speed, adapters for other memory systems, and the results.

### Experimental

- `Tuning`, `PassageSizes` and `ColumnWeights` can change in any release.

[0.1.0]: https://github.com/nicolaswehmeyer/memoryd/releases/tag/v0.1.0
