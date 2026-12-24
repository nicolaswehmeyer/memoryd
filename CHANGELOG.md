# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), with the exceptions the documentation of the crate names.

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
