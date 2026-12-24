# Comparison of 2026-12-24

The numbers behind [docs/comparison.md](../../../docs/comparison.md). `bench/compare/tables.py` writes its tables from
them.

| file | content |
|---|---|
| `locomo.json`, `longmemeval.json` | retrieval, time and space of each system, scored by `memoryd-bench score` |
| `answers-locomo.json`, `answers-longmemeval.json` | accuracy of the answers, and what storing cost mem0, from `answers_report.py` |
| `rounding.json` | more decimals for the values below |
| `losses.json` | which questions memoryd loses and why, from `losses.py` |
| `spending.json` | what the hosted models cost for this page, in dollars |

`locomo.json` and `longmemeval.json` have four decimals. Where the fourth is a five, rounding to three decimals could go
either way, so `rounding.json` has these values with seven, scored again from the same answers of the systems. The
documents round once, to the nearest, from the measured value.

The labels `release` are the released code of memoryd (`96b82c0`), `final` is `4906079`, `reworked` is `f6183de` and
`memoryd` is `d916e22`.
