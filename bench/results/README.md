# Results

What the benchmarks wrote, as numbers only. No file here contains text of a dataset.

| folder | content |
|---|---|
| `2026-12-24-9d43729aa7` | the run behind [docs/benchmarks.md](../../docs/benchmarks.md), with the library of `96b82c0` |
| `2026-12-24-9faaae319e` | the run after the first step of the tuning, before the search was reworked |
| `2026-12-25-version-0.2` | versions 0.1.0 and 0.2.0 on the development halves, their speed, also with German text, the printed tables of `languages`, `federation` and `models`, the memory of the local models in `memory.jsonl`, and the alternatives to the gate for injection |
| `2026-12-25-version-0.2.2` | versions 0.2.1 and 0.2.2 on the development halves and their speed, also with English, German and mixed prose, and the printed tables of `languages` and `mixed` |
| [`compare-2026-12-24`](compare-2026-12-24/README.md) | the runs behind [docs/comparison.md](../../docs/comparison.md) |

A folder is named after the day and the commit of the run that created it. A file with a `provenance` has its own commit
there, and that one counts. Two files are from an earlier commit than their folder says, `ebf46150e6`:

- `2026-12-24-9d43729aa7/tuning.json`: the first step of the tuning ran before the search was reworked and was not
  repeated.
- `2026-12-24-9faaae319e/speed.json`: only the harness changed between the two commits, not the library, so the speed
  was not measured again. The speed of the released code is in `2026-12-24-9d43729aa7/speed.json`.

In `2026-12-25-version-0.2` the files ending in `-0.1.0.json` say that they were `modified`: the library is that of the
tag, and the harness got what the comparison needs, the option `--half` in `bench/src/main.rs` and, for the speed, the
question of five common words in `bench/src/speed.rs` or the German texts of `bench/src/german.rs`. The same holds for
`german-0.2.1.json`, whose harness has the English and the mixed prose. `memory.jsonl` is
written by the examples `memory` and `memory_released` of `crates/memoryd-models`, on the same Mac and, for Linux, in
containers on it.

Its other text files and `memory.jsonl` are printed output without a `provenance`. `languages.txt` and `federation.txt`
are from the same commit as `summary.json`; the models and their memory were measured a few commits earlier,
and nothing that they depend on has changed since.

The `sources` value under `provenance` is a hash of the source files as they were when the run started. Example
sentences in comments, tests and documents of those commits were reworded afterwards, so hashing the files of the named
commit gives another value. The code that was measured is the same.
