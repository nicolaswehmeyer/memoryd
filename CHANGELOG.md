# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project follows
[Semantic Versioning](https://semver.org/spec/v2.0.0.html), with the exceptions the documentation of the crate names.

## [0.1.0] - Unreleased

The first version.

### Added

- The library `memoryd`: a store in one SQLite file with documents, conversations and a temporal knowledge graph.
  - Documents are split into passages at headings and blocks, and an edit keeps the references of unchanged passages.
  - Facts have a time, a weight and optionally a source. Relations are states, where a newer fact ends the older one, or
    events that fade with a half-life. Entities can be merged, and the merge taken back.
  - Search over words (FTS5), vectors supplied by the caller, the graph and recency, with an evidence gate, a character
    budget, and filters by kind, collection and time.
  - Stemming and stop words for ten languages.
  - Deletion of a source with its index entries, vectors and facts, and `purge` for the write-ahead log.
  - Redaction of common secret formats before text is stored, replaceable by a function of the caller.
  - Backup while the store is in use, and export and import as JSON Lines.
- The command line tool `memoryd`, with JSON output for every command.
- An MCP server over stdio, `memoryd mcp`, with six tools and a read-only mode.
- Bindings for Node.js 22 or later and for CPython 3.11 or later.
- A benchmark harness for LongMemEval, LoCoMo and speed, with plain FTS5 as the baseline, and its results.

### Experimental

- `Tuning`, `PassageSizes` and `ColumnWeights` can change in any release.

[0.1.0]: https://github.com/nicolaswehmeyer/memoryd/releases/tag/v0.1.0
