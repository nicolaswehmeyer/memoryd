# Results

What the benchmarks wrote, as numbers only. No file here contains text of a dataset.

| folder | content |
|---|---|
| `2026-12-24-d59950fca7` | the run behind [docs/benchmarks.md](../../docs/benchmarks.md), with the library of `33b8894` |
| `2026-12-24-8c368b13d5` | the run after the first step of the tuning, before the search was reworked |
| [`compare-2026-12-24`](compare-2026-12-24/README.md) | the runs behind [docs/comparison.md](../../docs/comparison.md) |

A folder is named after the day and the commit of the run that created it. Every file has its own commit under
`provenance`, and that one counts. Two files are from an earlier commit than their folder says, `d542534a1f`:

- `2026-12-24-d59950fca7/tuning.json`: the first step of the tuning ran before the search was reworked and was not
  repeated.
- `2026-12-24-8c368b13d5/speed.json`: only the harness changed between the two commits, not the library, so the speed
  was not measured again. The speed of the released code is in `2026-12-24-d59950fca7/speed.json`.
