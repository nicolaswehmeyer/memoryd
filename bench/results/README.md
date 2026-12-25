# Results

What the benchmarks wrote, as numbers only. No file here contains text of a dataset.

| folder | content |
|---|---|
| `2026-12-24-9d43729aa7` | the run behind [docs/benchmarks.md](../../docs/benchmarks.md), with the library of `96b82c0` |
| `2026-12-24-9faaae319e` | the run after the first step of the tuning, before the search was reworked |
| `2026-12-25-version-0.2` | version 0.1.0 and the state before version 0.2 on the development halves, their speed, and the printed tables of `languages`, `federation` and `models` |
| [`compare-2026-12-24`](compare-2026-12-24/README.md) | the runs behind [docs/comparison.md](../../docs/comparison.md) |

A folder is named after the day and the commit of the run that created it. Every file has its own commit under
`provenance`, and that one counts. Two files are from an earlier commit than their folder says, `ebf46150e6`:

- `2026-12-24-9d43729aa7/tuning.json`: the first step of the tuning ran before the search was reworked and was not
  repeated.
- `2026-12-24-9faaae319e/speed.json`: only the harness changed between the two commits, not the library, so the speed
  was not measured again. The speed of the released code is in `2026-12-24-9d43729aa7/speed.json`.

The `sources` value under `provenance` is a hash of the source files as they were when the run started. Example
sentences in comments, tests and documents of those commits were reworded afterwards, so hashing the files of the named
commit gives another value. The code that was measured is the same.
