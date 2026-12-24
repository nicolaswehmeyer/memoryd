# Adapters

Each adapter runs one other system on the exported benchmarks and writes what it returned; `memoryd-bench score` scores
all of them, and memoryd, with the same code. Run everything from the top folder of the repository.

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
| `mem0_adapter.py` | `mem0.txt` | `python mem0_adapter.py locomo` |
| `node/longmemory.mjs`, `node/qmd.mjs` | `node/package-lock.json`, Node.js 22 or newer | `node qmd.mjs locomo` |

An environment is made with `uv venv --python 3.12 bench/compare/.venv-<name>` and
`VIRTUAL_ENV=bench/compare/.venv-<name> uv pip sync bench/compare/<name>.txt`. The systems get a home directory below
`/tmp/memoryd-compare`, so they do not touch files of the user. `--sample 150` (for Node.js the second argument) takes a
fixed random sample of the histories; smaller samples are part of larger ones. An interrupted run continues.

For times, start with an empty home directory: Basic Memory keeps every history in one database there.

`answers.py` has a hosted model answer the questions from what the systems returned, and judge the answers. It and
`mem0_adapter.py` need an API key of OpenAI in `OPENAI_API_KEY`. mem0 costs about 2 dollars for LoCoMo and 12 for 100
histories of LongMemEval, the answers about 0.50 for each system on LoCoMo. Nothing more is sent once the ledger in the
cache reaches `SPENDING_LIMIT`, 38 dollars unless it is set.

`answers_report.py` prints accuracies and intervals, and `tables.py` writes all tables of `docs/comparison.md`.
