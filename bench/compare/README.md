# Adapters

Each adapter runs one other system on the exported benchmarks and writes what it returned; `memoryd-bench score` scores
all of them, and memoryd, with the same code. Run everything from the root of the repository.

```console
$ alias bench='cargo run --release -p memoryd-bench --features dense --'
$ bench fetch longmemeval locomo models
$ bench export                                  # histories, evidence and plain FTS5
$ bench own locomo --label memoryd              # memoryd as it is
$ bench score locomo bench/.cache/compare/locomo.{memoryd,fts5}.jsonl
```

The first file is what the others are compared with. `--half development` leaves out the test half.

| adapter | environment | command |
|---|---|---|
| `neutral.py`: bm25s, bge-small in Chroma, both fused, a reranker behind memoryd | `neutral.txt` | `python neutral.py locomo` |
| `mempalace_adapter.py` | `mempalace.txt` | `python mempalace_adapter.py locomo` |
| `basic_memory_adapter.py` | `basic-memory.txt` | `python basic_memory_adapter.py locomo` |
| `mem0_adapter.py` | `mem0.txt` and the spaCy model `en_core_web_sm` 3.8.0 | `python mem0_adapter.py locomo` |
| `node/longmemory.mjs`, `node/qmd.mjs` | `node/package-lock.json`, Node.js 22 or newer | `node qmd.mjs locomo` |

An environment is made with `uv venv --python 3.12 bench/compare/.venv-<name>` and
`VIRTUAL_ENV=bench/compare/.venv-<name> uv pip sync bench/compare/<name>.txt`. The systems get a home directory below
`/tmp/memoryd-compare`, so they do not touch files of the user. `--sample 150` (for Node.js the second argument) takes a
fixed random sample of the histories; smaller samples are part of larger ones. An interrupted run continues.

`answers.py` has a local model answer the questions from what the systems returned, and judge the answers.
