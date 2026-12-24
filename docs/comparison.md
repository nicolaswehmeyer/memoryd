# memoryd and other memory systems

How memoryd compares with other memory for agents on two public benchmarks, measured in one harness, and where it
loses. [benchmarks.md](benchmarks.md) has the benchmarks, their licences, the metrics and how memoryd was tuned.

## In short

- **Finding the evidence.** With vectors from a small model, 4000 characters from memoryd hold 0.852 of the evidence
  on LoCoMo and 0.822 on LongMemEval. A plain combination of BM25 and the same vectors has 0.765 and 0.676. Without
  vectors memoryd has 0.773 and 0.778, but on LongMemEval that combination finds more among the first ten turns, and
  more often every session.
- **Answers.** A model reaches an accuracy of 0.786 on LoCoMo when it reads what memoryd returns with vectors, and 0.780
  when it reads the memories of mem0. On both benchmarks the difference between the two is within the 95% interval of
  chance. Without vectors memoryd was behind on LoCoMo, at 0.727, when that was last measured.
- **Cost of writing.** mem0 calls a language model for every message it stores: $1.90 and 5.4 hours of calls
  for the ten conversations of LoCoMo. memoryd calls none, and neither do the other systems here.
- **Time of a search.** On LoCoMo memoryd searches in about a millisecond. With the time to embed the question on the
  CPU it takes 16.2 ms, longer than the fused baseline with its model on the GPU (4.4 ms) and MemPalace (8.3 ms).
- **memoryd loses** without vectors, on dates, on questions that assume something false, and on turns that do not say
  what they are about. See [Where memoryd loses](#where-memoryd-loses).

These numbers are not those the projects publish. The answering model, the judge, the prompt, the amount of context
and the turns that count differ. The results mem0 publishes are those of its hosted platform, "which includes
proprietary optimizations not available in the open-source SDK"
([README of 2.2.1](https://github.com/mem0ai/mem0/blob/v2.2.1/README.md)).

Accuracies and shares are decimals from 0 to 1: 0.786 stands for 78.6%. Every number is rounded to the nearest from the
[result files](../bench/results/compare-2026-12-24/README.md).

## What was compared

Every system ran as its documentation or its own benchmark uses it, with default settings, on 2026-12-24. Nothing was
tuned for any of them. `bench/compare/` has an adapter for each and the exact versions of everything it installs.

| system | version | licence | how it was used |
|---|---|---|---|
| [mem0](https://github.com/mem0ai/mem0) | 2.2.1, open source | Apache-2.0 | as in its [own benchmark](https://github.com/mem0ai/memory-benchmarks): one `add` for a turn of LoCoMo, one for a pair of turns of LongMemEval; `nlp` extra and FastEmbed for its keyword search; `gpt-6-luna` and `text-embedding-3-small` |
| [MemPalace](https://github.com/MemPalace/mempalace) | 3.12.0 | MIT | `mine --mode convos` on chats exported as Claude.ai and Slack files; its default embedding model all-MiniLM-L6-v2 |
| [LongMemory](https://github.com/CaviraOSS/LongMemory), formerly OpenMemory | 2.1.6 | Apache-2.0 | as in its own benchmark: an event for every turn, associative recall |
| [qmd](https://github.com/tobi/qmd) | 2.9.0 | MIT | a Markdown file for each session; the full pipeline with its default models |
| [Basic Memory](https://github.com/basicmachines-co/basic-memory) | 1.1.0 | AGPL-3.0 | as in its own benchmark: a note for each session, hybrid search over MCP; its default embedding model bge-small |
| [bm25s](https://github.com/xhluca/bm25s) | 0.3.17 | MIT | whole turns, English stop words and stemming |
| bge-small in [Chroma](https://github.com/chroma-core/chroma) | Chroma 1.5.9 | Apache-2.0, the model MIT | whole turns, `bge-small-en-v1.5` with its query instruction, cosine |
| the last two together | | | 50 results of each, reciprocal rank fusion with k = 60 |
| plain FTS5 | the SQLite of memoryd | public domain | raw turns, default settings, no names of speakers |

What each of them is:

- **mem0** has a language model write facts out of every message and stores those, with their entities, for search.
- **MemPalace** keeps chats word for word, cut into pieces of a question and its reply, and searches them by meaning.
- **LongMemory** keeps events with the time they were true and recorded, and relations such as one fact replacing
  another.
- **qmd** is a search engine for Markdown files on one computer that adds local models for expanding a question and
  for reranking.
- **Basic Memory** keeps notes as Markdown files that people and agents both edit, with an index over them.
- **bm25s** and **Chroma** are a library for BM25 and a vector store, here as neutral baselines.

We searched the licences and source trees of the five memory systems, and the licences of the other two, for terms that
restrict measuring or publishing results. We found no such terms; this is not legal advice. The hosted service of mem0
was not used.

memoryd is the version of commit `33b8894`, the release, with its defaults, in three rows: words only; with vectors of
`bge-small-en-v1.5`; and with `ms-marco-MiniLM-L6-v2` as a reranker for the first 50 passages besides. Other versions
are named where they appear: "first version" is commit `6b650f8`, "second version" `ce62a62`, "before the rework"
`9bc0bde`.

**The models were the full-precision versions**, run by ONNX Runtime. The command line tool downloads 8-bit versions of
the same models. For `bge-small-en-v1.5` the two were compared on the development halves with an earlier version of the
search: 4000 characters held 0.792 of the evidence with the 8-bit model and 0.801 with the full one on LoCoMo, and 0.781
and 0.786 on LongMemEval ([decisions.md](decisions.md#models-of-the-command-line-tool)). Answers and speed were not
measured with the 8-bit model.

What had to differ from the plain defaults:

- **mem0.** Its default model `gpt-5-mini` has been retired. `gpt-6-luna` ran instead, the replacement on its main
  branch. Its open-source `add` accepts no date, so every message starts with the date of its session and an instruction
  explains it. Without that every "yesterday" would have been resolved to 2026. This adaptation favours mem0.
- **MemPalace** needs `tokenizers` below version 1; a fresh installation fails without it.
- **LongMemory** has no embedding model by default and uses hashes. The better row has `nomic-embed-text`, the default
  of its Ollama provider. It returns excerpts of turns. In the retrieval tables a whole turn counts for an excerpt,
  which is too good for it; its answers are the fair measure.
- **All** systems but plain FTS5 get the name of the speaker, in the text or in a field for it.
- **Basic Memory** keeps all histories as projects in one database. With 150 other projects in it, its evidence in
  4000 characters on LoCoMo was 0.615 instead of 0.620, and a search took 97 ms instead of 19. The tables have the run
  that began with an empty database; on LongMemEval the database grew to those 150.

Not measured, for time and budget: **Graphiti** and **Letta**. Graphiti needs a [graph
database](https://github.com/getzep/graphiti/blob/25279ec4ce3bb15c31adfd3bcd4f37093de8c099/README.md#installation), and
its
[`add_episode`](https://github.com/getzep/graphiti/blob/25279ec4ce3bb15c31adfd3bcd4f37093de8c099/graphiti_core/graphiti.py#L1388)
calls a model at least twice for a message, for its entities and for its facts. Letta runs agents that [rewrite their
own memory](https://github.com/letta-ai/letta-code#feature-overview), so its results would also depend on the agent. A
local model was tried first for mem0 and given up in favour of the hosted one; no result of it is reported.

## Finding the evidence

The metrics are those of `benchmarks.md`, with one difference: a turn counts as returned from 200 characters of it on,
or half of it if it is shorter. A chunk with several turns gives a rank to each, which is a disadvantage for qmd,
Basic Memory and MemPalace in the columns about turns. Sessions and the evidence in 4000 characters are fair to all.
For that column every system is asked for 50 results, and the first 4000 characters of them count. In brackets is the
difference to memoryd + bge-small with its 95% interval. mem0 has no row, because its memories are not turns and
cannot be matched with the evidence.

A turn memoryd adds because it stands beside a hit is a result like any other: it takes a rank, its characters count,
and it is right only if the benchmark marks it as evidence.

### LoCoMo, test half

<!-- locomo-test: begin -->

| system | questions | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 762 | 0.808 | 0.763 | 0.596 | 0.852 |
| memoryd, words only | 762 | 0.786 (-0.022, -0.042 to -0.003) | 0.692 (-0.071, -0.094 to -0.050) | 0.559 (-0.037, -0.051 to -0.022) | 0.773 (-0.079, -0.099 to -0.060) |
| memoryd + bge-small + reranker | 762 | 0.805 (-0.003, -0.022 to +0.017) | 0.755 (-0.009, -0.030 to +0.012) | 0.626 (+0.030, +0.012 to +0.049) | 0.837 (-0.015, -0.031 to +0.000) |
| memoryd before the rework | 762 | 0.782 (-0.026, -0.049 to -0.004) | 0.606 (-0.157, -0.184 to -0.131) | 0.472 (-0.123, -0.142 to -0.104) | 0.664 (-0.187, -0.214 to -0.161) |
| memoryd before the rework + bge-small | 762 | 0.771 (-0.037, -0.054 to -0.020) | 0.661 (-0.102, -0.124 to -0.081) | 0.493 (-0.103, -0.119 to -0.088) | 0.784 (-0.067, -0.085 to -0.050) |
| memoryd before the rework + bge-reranker-v2-m3 | 762 | 0.791 (-0.017, -0.039 to +0.005) | 0.653 (-0.110, -0.136 to -0.085) | 0.505 (-0.091, -0.112 to -0.069) | 0.693 (-0.159, -0.185 to -0.133) |
| plain FTS5 | 762 | 0.686 (-0.122, -0.153 to -0.093) | 0.486 (-0.277, -0.309 to -0.246) | 0.357 (-0.239, -0.262 to -0.215) | 0.594 (-0.258, -0.288 to -0.228) |
| bm25s | 762 | 0.718 (-0.089, -0.116 to -0.064) | 0.549 (-0.214, -0.243 to -0.185) | 0.416 (-0.180, -0.201 to -0.159) | 0.656 (-0.196, -0.223 to -0.168) |
| bge-small in Chroma | 762 | 0.703 (-0.105, -0.130 to -0.080) | 0.578 (-0.186, -0.215 to -0.157) | 0.412 (-0.184, -0.206 to -0.163) | 0.721 (-0.131, -0.155 to -0.108) |
| bm25s + bge-small, RRF | 762 | 0.750 (-0.058, -0.078 to -0.038) | 0.616 (-0.147, -0.173 to -0.122) | 0.470 (-0.126, -0.143 to -0.109) | 0.765 (-0.087, -0.107 to -0.068) |
| MemPalace | 762 | 0.754 (-0.054, -0.079 to -0.029) | 0.610 (-0.153, -0.182 to -0.124) | 0.396 (-0.200, -0.223 to -0.177) | 0.704 (-0.148, -0.175 to -0.122) |
| LongMemory, built-in hashing | 762 | 0.658 (-0.150, -0.180 to -0.121) | 0.490 (-0.273, -0.306 to -0.241) | 0.382 (-0.214, -0.238 to -0.189) | 0.537 (-0.314, -0.347 to -0.282) |
| LongMemory + nomic-embed-text | 762 | 0.736 (-0.072, -0.096 to -0.050) | 0.612 (-0.151, -0.180 to -0.122) | 0.488 (-0.107, -0.129 to -0.086) | 0.646 (-0.206, -0.236 to -0.178) |
| qmd | 762 | 0.746 (-0.062, -0.088 to -0.036) | 0.151 (-0.612, -0.646 to -0.577) | 0.076 (-0.520, -0.548 to -0.491) | 0.427 (-0.425, -0.462 to -0.388) |
| qmd without expansion and reranker | 762 | 0.492 (-0.316, -0.353 to -0.278) | 0.170 (-0.593, -0.628 to -0.558) | 0.085 (-0.510, -0.540 to -0.481) | 0.347 (-0.505, -0.541 to -0.467) |
| Basic Memory | 762 | 0.751 (-0.057, -0.080 to -0.033) | 0.480 (-0.283, -0.318 to -0.247) | 0.298 (-0.298, -0.327 to -0.269) | 0.620 (-0.232, -0.265 to -0.200) |

Evidence in 4000 characters by question type:

| system | multi-hop | open-domain | single-hop | temporal | adversarial |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 0.666 | 0.572 | 0.916 | 0.910 | 0.828 |
| memoryd, words only | 0.536 | 0.405 | 0.864 | 0.827 | 0.856 |
| memoryd + bge-small + reranker | 0.659 | 0.479 | 0.904 | 0.902 | 0.784 |
| memoryd before the rework | 0.459 | 0.298 | 0.747 | 0.717 | 0.767 |
| memoryd before the rework + bge-small | 0.589 | 0.545 | 0.852 | 0.831 | 0.807 |
| memoryd before the rework + bge-reranker-v2-m3 | 0.469 | 0.305 | 0.781 | 0.750 | 0.777 |
| plain FTS5 | 0.275 | 0.255 | 0.713 | 0.633 | 0.700 |
| bm25s | 0.412 | 0.273 | 0.758 | 0.695 | 0.753 |
| bge-small in Chroma | 0.554 | 0.510 | 0.772 | 0.779 | 0.612 |
| bm25s + bge-small, RRF | 0.539 | 0.450 | 0.853 | 0.804 | 0.828 |
| MemPalace | 0.409 | 0.283 | 0.831 | 0.727 | 0.821 |
| LongMemory, built-in hashing | 0.318 | 0.174 | 0.614 | 0.614 | 0.302 |
| LongMemory + nomic-embed-text | 0.403 | 0.273 | 0.724 | 0.739 | 0.398 |
| qmd | 0.241 | 0.208 | 0.484 | 0.484 | 0.426 |
| qmd without expansion and reranker | 0.184 | 0.190 | 0.410 | 0.356 | 0.391 |
| Basic Memory | 0.282 | 0.288 | 0.745 | 0.656 | 0.758 |

<!-- locomo-test: end -->

### LongMemEval, test half

<!-- longmemeval-test: begin -->

| system | questions | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 233 | 0.940 | 0.866 | 0.707 | 0.822 |
| memoryd, words only | 233 | 0.871 (-0.069, -0.103 to -0.039) | 0.826 (-0.040, -0.069 to -0.012) | 0.686 (-0.022, -0.044 to +0.001) | 0.778 (-0.043, -0.074 to -0.013) |
| memoryd + bge-small + reranker | 233 | 0.923 (-0.017, -0.043 to +0.004) | 0.908 (+0.042, +0.015 to +0.071) | 0.750 (+0.043, +0.013 to +0.072) | 0.840 (+0.019, -0.018 to +0.056) |
| memoryd before the rework | 233 | 0.876 (-0.064, -0.099 to -0.034) | 0.775 (-0.091, -0.126 to -0.056) | 0.633 (-0.074, -0.105 to -0.044) | 0.689 (-0.133, -0.174 to -0.093) |
| memoryd before the rework + bge-small | 233 | 0.923 (-0.017, -0.034 to -0.004) | 0.829 (-0.037, -0.059 to -0.016) | 0.632 (-0.075, -0.099 to -0.051) | 0.697 (-0.124, -0.159 to -0.090) |
| memoryd before the rework + bge-reranker-v2-m3 | 233 | 0.914 (-0.026, -0.052 to +0.000) | 0.800 (-0.066, -0.099 to -0.035) | 0.663 (-0.045, -0.078 to -0.012) | 0.707 (-0.115, -0.156 to -0.076) |
| plain FTS5 | 233 | 0.828 (-0.112, -0.155 to -0.073) | 0.770 (-0.096, -0.134 to -0.059) | 0.641 (-0.067, -0.102 to -0.032) | 0.662 (-0.159, -0.205 to -0.114) |
| bm25s | 233 | 0.871 (-0.069, -0.103 to -0.039) | 0.804 (-0.062, -0.096 to -0.029) | 0.667 (-0.041, -0.072 to -0.010) | 0.676 (-0.146, -0.190 to -0.105) |
| bge-small in Chroma | 233 | 0.927 (-0.013, -0.039 to +0.013) | 0.831 (-0.035, -0.076 to +0.006) | 0.625 (-0.082, -0.117 to -0.047) | 0.679 (-0.143, -0.194 to -0.091) |
| bm25s + bge-small, RRF | 233 | 0.931 (-0.009, -0.030 to +0.013) | 0.859 (-0.007, -0.038 to +0.025) | 0.663 (-0.045, -0.072 to -0.018) | 0.676 (-0.146, -0.190 to -0.103) |
| MemPalace | 233 | 0.893 (-0.047, -0.077 to -0.017) | 0.767 (-0.099, -0.137 to -0.061) | 0.578 (-0.129, -0.161 to -0.099) | 0.688 (-0.134, -0.178 to -0.090) |

Evidence in 4000 characters by question type:

| system | knowledge-update | multi-session | single-session-assistant | single-session-preference | single-session-user | temporal-reasoning |
|---|---:|---:|---:|---:|---:|---:|
| memoryd + bge-small | 0.925 | 0.686 | 0.958 | 0.667 | 0.933 | 0.830 |
| memoryd, words only | 0.887 | 0.624 | 0.875 | 0.518 | 0.967 | 0.812 |
| memoryd + bge-small + reranker | 0.887 | 0.786 | 0.875 | 0.693 | 0.967 | 0.834 |
| memoryd before the rework | 0.787 | 0.558 | 0.792 | 0.412 | 0.900 | 0.697 |
| memoryd before the rework + bge-small | 0.713 | 0.582 | 0.833 | 0.649 | 0.833 | 0.697 |
| memoryd before the rework + bge-reranker-v2-m3 | 0.787 | 0.649 | 0.833 | 0.377 | 0.967 | 0.634 |
| plain FTS5 | 0.762 | 0.474 | 0.833 | 0.377 | 0.917 | 0.682 |
| bm25s | 0.867 | 0.516 | 0.833 | 0.281 | 0.883 | 0.671 |
| bge-small in Chroma | 0.642 | 0.622 | 0.958 | 0.746 | 0.750 | 0.591 |
| bm25s + bge-small, RRF | 0.742 | 0.588 | 0.833 | 0.491 | 0.850 | 0.629 |
| MemPalace | 0.758 | 0.539 | 0.917 | 0.518 | 0.967 | 0.614 |

<!-- longmemeval-test: end -->

Two systems store too slowly for all 500 histories. They ran on 150 of them, chosen by a hash of their ids. Their
means are not comparable with the table above. The differences in brackets are, because they compare the same
questions:

<!-- longmemeval-sample: begin -->

| system | questions | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| LongMemory + nomic-embed-text | 66 | 0.894 (-0.061, -0.121 to -0.015) | 0.889 (-0.009, -0.067 to +0.045) | 0.743 (-0.002, -0.054 to +0.049) | 0.894 (+0.048, -0.013 to +0.109) |
| Basic Memory | 66 | 0.924 (-0.030, -0.076 to +0.000) | 0.799 (-0.098, -0.159 to -0.038) | 0.579 (-0.166, -0.232 to -0.102) | 0.713 (-0.133, -0.215 to -0.051) |

<!-- longmemeval-sample: end -->

For LongMemory whole turns count, as said above, so its last column is an upper bound.

qmd did not run on LongMemEval: with about a second for each question and the time to embed, the sample would have
been too small to say anything.

### The test halves were evaluated three times

The settings were chosen on the development halves before the test halves were run. The plan was a single run, with the
first reworked version. The library then changed twice, each time after measurements on the development halves only, and
each time the test halves were run again so that the numbers here belong to the released code. The results of the first
run were known by then, so the later runs are not independent of it. All three:

LoCoMo:

<!-- locomo-runs: begin -->

|  | commit | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd, words only | `6b650f8` | 0.792 | 0.640 | 0.513 | 0.688 |
| memoryd, words only | `ce62a62` | 0.800 | 0.666 | 0.516 | 0.747 |
| memoryd, words only | `33b8894` | 0.786 | 0.692 | 0.559 | 0.773 |
| memoryd + bge-small | `6b650f8` | 0.809 | 0.707 | 0.547 | 0.808 |
| memoryd + bge-small | `ce62a62` | 0.811 | 0.739 | 0.553 | 0.836 |
| memoryd + bge-small | `33b8894` | 0.808 | 0.763 | 0.596 | 0.852 |
| memoryd + bge-small + reranker | `6b650f8` | 0.804 | 0.742 | 0.619 | 0.813 |
| memoryd + bge-small + reranker | `ce62a62` | 0.805 | 0.750 | 0.625 | 0.829 |
| memoryd + bge-small + reranker | `33b8894` | 0.805 | 0.755 | 0.626 | 0.837 |

<!-- locomo-runs: end -->

LongMemEval:

<!-- longmemeval-runs: begin -->

|  | commit | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd, words only | `6b650f8` | 0.884 | 0.810 | 0.675 | 0.740 |
| memoryd, words only | `ce62a62` | 0.871 | 0.826 | 0.686 | 0.778 |
| memoryd, words only | `33b8894` | 0.871 | 0.826 | 0.686 | 0.778 |
| memoryd + bge-small | `6b650f8` | 0.936 | 0.849 | 0.684 | 0.778 |
| memoryd + bge-small | `ce62a62` | 0.940 | 0.866 | 0.707 | 0.822 |
| memoryd + bge-small | `33b8894` | 0.940 | 0.866 | 0.707 | 0.822 |
| memoryd + bge-small + reranker | `6b650f8` | 0.923 | 0.904 | 0.749 | 0.835 |
| memoryd + bge-small + reranker | `ce62a62` | 0.923 | 0.908 | 0.750 | 0.840 |
| memoryd + bge-small + reranker | `33b8894` | 0.923 | 0.908 | 0.750 | 0.840 |

<!-- longmemeval-runs: end -->

Between the first and the second version came the turns beside a hit, resolved dates and the text for a prompt.
Between the second and the third a preference for the speaker a question names, which does nothing on LongMemEval,
where turns have no names.

The test halves had also been seen with the versions before the rework, see `benchmarks.md`. In the first run the rows
with the reranker were computed again after two processes had written the same file; the repeated numbers for
LongMemEval were identical.

<details><summary>Development halves</summary>

<!-- locomo-development: begin -->

| system | questions | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 778 | 0.825 | 0.760 | 0.610 | 0.852 |
| memoryd, words only | 778 | 0.800 (-0.025, -0.044 to -0.005) | 0.694 (-0.066, -0.087 to -0.045) | 0.577 (-0.033, -0.047 to -0.019) | 0.779 (-0.072, -0.094 to -0.051) |
| memoryd + bge-small + reranker | 778 | 0.818 (-0.006, -0.027 to +0.014) | 0.759 (-0.000, -0.021 to +0.020) | 0.644 (+0.034, +0.015 to +0.052) | 0.851 (-0.001, -0.014 to +0.012) |
| memoryd before the rework | 778 | 0.766 (-0.058, -0.081 to -0.036) | 0.614 (-0.146, -0.171 to -0.120) | 0.474 (-0.136, -0.155 to -0.117) | 0.684 (-0.168, -0.194 to -0.142) |
| memoryd before the rework + bge-small | 778 | 0.787 (-0.037, -0.055 to -0.019) | 0.663 (-0.097, -0.118 to -0.077) | 0.504 (-0.105, -0.121 to -0.090) | 0.782 (-0.070, -0.089 to -0.052) |
| memoryd before the rework + bge-reranker-v2-m3 | 778 | 0.779 (-0.045, -0.070 to -0.022) | 0.661 (-0.099, -0.123 to -0.074) | 0.520 (-0.090, -0.111 to -0.069) | 0.703 (-0.148, -0.174 to -0.123) |
| plain FTS5 | 778 | 0.711 (-0.114, -0.142 to -0.085) | 0.492 (-0.268, -0.299 to -0.236) | 0.357 (-0.252, -0.275 to -0.229) | 0.609 (-0.242, -0.272 to -0.214) |
| bm25s | 778 | 0.745 (-0.080, -0.106 to -0.055) | 0.554 (-0.206, -0.234 to -0.178) | 0.413 (-0.197, -0.218 to -0.176) | 0.675 (-0.176, -0.202 to -0.151) |
| bge-small in Chroma | 778 | 0.715 (-0.110, -0.135 to -0.084) | 0.592 (-0.168, -0.196 to -0.141) | 0.427 (-0.183, -0.205 to -0.161) | 0.738 (-0.113, -0.136 to -0.091) |
| bm25s + bge-small, RRF | 778 | 0.766 (-0.058, -0.080 to -0.037) | 0.648 (-0.112, -0.134 to -0.090) | 0.487 (-0.123, -0.140 to -0.106) | 0.777 (-0.075, -0.094 to -0.058) |
| MemPalace | 778 | 0.781 (-0.044, -0.068 to -0.019) | 0.625 (-0.135, -0.163 to -0.106) | 0.409 (-0.201, -0.223 to -0.178) | 0.736 (-0.116, -0.141 to -0.090) |
| LongMemory, built-in hashing | 778 | 0.632 (-0.192, -0.223 to -0.161) | 0.487 (-0.272, -0.303 to -0.241) | 0.386 (-0.224, -0.248 to -0.199) | 0.543 (-0.309, -0.340 to -0.278) |
| LongMemory + nomic-embed-text | 778 | 0.739 (-0.085, -0.108 to -0.062) | 0.613 (-0.146, -0.173 to -0.119) | 0.497 (-0.113, -0.134 to -0.092) | 0.658 (-0.194, -0.222 to -0.166) |
| qmd | 778 | 0.756 (-0.068, -0.097 to -0.040) | 0.151 (-0.608, -0.643 to -0.574) | 0.075 (-0.535, -0.563 to -0.506) | 0.432 (-0.420, -0.457 to -0.384) |
| qmd without expansion and reranker | 778 | 0.515 (-0.310, -0.346 to -0.274) | 0.169 (-0.590, -0.625 to -0.555) | 0.088 (-0.522, -0.551 to -0.493) | 0.370 (-0.482, -0.517 to -0.447) |
| Basic Memory | 778 | 0.761 (-0.063, -0.089 to -0.039) | 0.524 (-0.236, -0.271 to -0.200) | 0.329 (-0.281, -0.310 to -0.251) | 0.659 (-0.193, -0.224 to -0.162) |

Evidence in 4000 characters by question type:

| system | multi-hop | open-domain | single-hop | temporal | adversarial |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 0.661 | 0.630 | 0.925 | 0.908 | 0.807 |
| memoryd, words only | 0.562 | 0.456 | 0.872 | 0.840 | 0.857 |
| memoryd + bge-small + reranker | 0.679 | 0.643 | 0.912 | 0.918 | 0.790 |
| memoryd before the rework | 0.480 | 0.407 | 0.751 | 0.787 | 0.777 |
| memoryd before the rework + bge-small | 0.606 | 0.619 | 0.834 | 0.862 | 0.831 |
| memoryd before the rework + bge-reranker-v2-m3 | 0.506 | 0.422 | 0.767 | 0.810 | 0.799 |
| plain FTS5 | 0.307 | 0.374 | 0.690 | 0.763 | 0.729 |
| bm25s | 0.430 | 0.446 | 0.745 | 0.799 | 0.792 |
| bge-small in Chroma | 0.552 | 0.561 | 0.802 | 0.804 | 0.632 |
| bm25s + bge-small, RRF | 0.549 | 0.615 | 0.850 | 0.851 | 0.823 |
| MemPalace | 0.415 | 0.481 | 0.853 | 0.810 | 0.881 |
| LongMemory, built-in hashing | 0.298 | 0.326 | 0.599 | 0.701 | 0.292 |
| LongMemory + nomic-embed-text | 0.423 | 0.387 | 0.724 | 0.794 | 0.379 |
| qmd | 0.196 | 0.165 | 0.492 | 0.584 | 0.494 |
| qmd without expansion and reranker | 0.180 | 0.178 | 0.449 | 0.400 | 0.437 |
| Basic Memory | 0.319 | 0.393 | 0.794 | 0.706 | 0.838 |

<!-- locomo-development: end -->

<!-- longmemeval-development: begin -->

| system | questions | sessions all@5 | turns share@10 | turns nDCG@10 | evidence in 4000 characters |
|---|---:|---:|---:|---:|---:|
| memoryd + bge-small | 237 | 0.920 | 0.875 | 0.725 | 0.829 |
| memoryd, words only | 237 | 0.831 (-0.089, -0.127 to -0.055) | 0.832 (-0.042, -0.071 to -0.015) | 0.700 (-0.024, -0.048 to -0.001) | 0.783 (-0.046, -0.076 to -0.018) |
| memoryd + bge-small + reranker | 237 | 0.941 (+0.021, -0.008 to +0.051) | 0.897 (+0.023, -0.005 to +0.050) | 0.737 (+0.012, -0.016 to +0.040) | 0.819 (-0.010, -0.044 to +0.023) |
| memoryd before the rework | 237 | 0.810 (-0.110, -0.152 to -0.072) | 0.787 (-0.088, -0.123 to -0.053) | 0.619 (-0.106, -0.135 to -0.078) | 0.691 (-0.138, -0.179 to -0.098) |
| memoryd before the rework + bge-small | 237 | 0.911 (-0.008, -0.034 to +0.013) | 0.840 (-0.034, -0.056 to -0.015) | 0.643 (-0.082, -0.104 to -0.059) | 0.747 (-0.082, -0.110 to -0.056) |
| memoryd before the rework + bge-reranker-v2-m3 | 237 | 0.899 (-0.021, -0.051 to +0.008) | 0.810 (-0.065, -0.100 to -0.031) | 0.668 (-0.057, -0.089 to -0.024) | 0.731 (-0.098, -0.140 to -0.059) |
| plain FTS5 | 237 | 0.772 (-0.148, -0.198 to -0.101) | 0.772 (-0.103, -0.143 to -0.064) | 0.645 (-0.080, -0.114 to -0.047) | 0.673 (-0.156, -0.202 to -0.112) |
| bm25s | 237 | 0.810 (-0.110, -0.152 to -0.072) | 0.803 (-0.072, -0.108 to -0.037) | 0.661 (-0.064, -0.096 to -0.033) | 0.685 (-0.144, -0.190 to -0.099) |
| bge-small in Chroma | 237 | 0.907 (-0.013, -0.046 to +0.021) | 0.830 (-0.045, -0.078 to -0.013) | 0.632 (-0.093, -0.123 to -0.062) | 0.673 (-0.156, -0.197 to -0.116) |
| bm25s + bge-small, RRF | 237 | 0.899 (-0.021, -0.051 to +0.004) | 0.846 (-0.028, -0.058 to -0.001) | 0.674 (-0.051, -0.074 to -0.029) | 0.727 (-0.102, -0.138 to -0.068) |
| MemPalace | 237 | 0.840 (-0.080, -0.118 to -0.046) | 0.751 (-0.123, -0.162 to -0.087) | 0.580 (-0.145, -0.176 to -0.115) | 0.706 (-0.123, -0.164 to -0.083) |

Evidence in 4000 characters by question type:

| system | knowledge-update | multi-session | single-session-assistant | single-session-preference | single-session-user | temporal-reasoning |
|---|---:|---:|---:|---:|---:|---:|
| memoryd + bge-small | 0.922 | 0.707 | 0.906 | 0.833 | 0.971 | 0.786 |
| memoryd, words only | 0.953 | 0.649 | 0.875 | 0.591 | 0.941 | 0.730 |
| memoryd + bge-small + reranker | 0.984 | 0.741 | 0.875 | 0.788 | 0.941 | 0.729 |
| memoryd before the rework | 0.844 | 0.509 | 0.906 | 0.409 | 0.912 | 0.613 |
| memoryd before the rework + bge-small | 0.797 | 0.636 | 0.875 | 0.636 | 0.912 | 0.696 |
| memoryd before the rework + bge-reranker-v2-m3 | 0.938 | 0.574 | 0.969 | 0.364 | 0.941 | 0.613 |
| plain FTS5 | 0.859 | 0.450 | 0.906 | 0.409 | 0.882 | 0.611 |
| bm25s | 0.875 | 0.493 | 0.938 | 0.455 | 0.824 | 0.616 |
| bge-small in Chroma | 0.656 | 0.593 | 0.906 | 0.697 | 0.882 | 0.534 |
| bm25s + bge-small, RRF | 0.797 | 0.624 | 0.906 | 0.576 | 0.912 | 0.633 |
| MemPalace | 0.844 | 0.463 | 0.938 | 0.515 | 0.941 | 0.660 |

<!-- longmemeval-development: end -->

</details>

## Answers

A model gets the question and the first 4000 characters a system returns, and answers. Another call judges the answer.
Model, prompt, budget and judge are the same for all.

- **LoCoMo**, all 1540 questions that have an answer, both halves: `gpt-4o-mini-2024-07-18` answers and judges, with
  the prompts mem0 published with its first paper (`evaluation/` in its repository at v1.0.0). They have two lists of
  memories, one for each speaker; here it is one list. The 446 adversarial questions are a column of their own.
- **LongMemEval**, 100 histories chosen by a hash of their ids, 98 of them with an answer: the prompts of its
  repository, `gpt-4o-2024-08-06` answers and judges.
- `the marked evidence` is what the benchmark says is needed, `no context` is nothing at all.
- memoryd writes the text for a prompt itself with its function `context`: turns below their conversation and day,
  with speakers, and with the days that "last week" means in brackets. All others are written as `[date] speaker:
  text`; the rows of memoryd marked "common format" too. Where a system returns several turns in one piece, a second
  row has date and speaker in front of each.
- The released version was asked once, with bge-small on LoCoMo. The other rows of memoryd are from the second
  version; they were not repeated, to limit the cost. On LongMemEval the two versions return the same results.

### LoCoMo

<!-- locomo-answers: begin -->

| system | accuracy | minus mem0 | multi-hop | open-domain | single-hop | temporal | adversarial refused | word F1 | without wrong keys |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| mem0 | 0.780 (0.760 to 0.800) | - | 0.631 | 0.521 | 0.847 | 0.813 | 0.496 | 0.533 | 0.806 |
| memoryd + bge-small (release) | 0.786 (0.766 to 0.806) | +0.006 (-0.014 to +0.027) | 0.645 | 0.438 | 0.868 | 0.801 | 0.321 | 0.549 | 0.811 |
| second version + bge-small + reranker | 0.781 (0.760 to 0.801) | +0.001 (-0.021 to +0.022) | 0.684 | 0.458 | 0.845 | 0.791 | 0.323 | 0.548 | 0.799 |
| second version + bge-small | 0.776 (0.755 to 0.796) | -0.004 (-0.025 to +0.016) | 0.624 | 0.427 | 0.859 | 0.798 | 0.307 | 0.538 | 0.798 |
| second version, words only | 0.727 (0.705 to 0.750) | -0.053 (-0.076 to -0.031) | 0.543 | 0.438 | 0.807 | 0.766 | 0.325 | 0.507 | 0.749 |
| second version + bge-small + reranker, common format | 0.771 (0.750 to 0.792) | -0.008 (-0.031 to +0.014) | 0.684 | 0.458 | 0.839 | 0.763 | 0.339 | 0.554 | 0.792 |
| second version + bge-small, common format | 0.762 (0.741 to 0.783) | -0.018 (-0.040 to +0.003) | 0.652 | 0.438 | 0.847 | 0.735 | 0.325 | 0.545 | 0.780 |
| second version, words only, common format | 0.706 (0.682 to 0.729) | -0.074 (-0.097 to -0.052) | 0.546 | 0.406 | 0.798 | 0.695 | 0.377 | 0.510 | 0.727 |
| first version + bge-small + reranker, common format | 0.762 (0.740 to 0.782) | -0.018 (-0.041 to +0.004) | 0.691 | 0.469 | 0.829 | 0.735 | 0.339 | 0.540 | 0.783 |
| first version + bge-small, common format | 0.740 (0.718 to 0.762) | -0.040 (-0.062 to -0.018) | 0.624 | 0.479 | 0.822 | 0.707 | 0.327 | 0.530 | 0.761 |
| first version, words only, common format | 0.673 (0.649 to 0.697) | -0.106 (-0.131 to -0.084) | 0.564 | 0.427 | 0.741 | 0.667 | 0.383 | 0.486 | 0.696 |
| memoryd before the rework + bge-small | 0.723 (0.700 to 0.745) | -0.057 (-0.081 to -0.035) | 0.624 | 0.479 | 0.792 | 0.701 | 0.348 | 0.517 | 0.743 |
| memoryd before the rework + bge-reranker-v2-m3 | 0.696 (0.673 to 0.719) | -0.084 (-0.106 to -0.061) | 0.585 | 0.438 | 0.761 | 0.701 | 0.374 | 0.491 | 0.715 |
| memoryd before the rework | 0.660 (0.635 to 0.682) | -0.120 (-0.144 to -0.097) | 0.539 | 0.448 | 0.722 | 0.667 | 0.388 | 0.476 | 0.681 |
| memoryd before the rework, ten hits | 0.638 (0.614 to 0.662) | -0.142 (-0.167 to -0.118) | 0.468 | 0.417 | 0.718 | 0.642 | 0.406 | 0.464 | 0.654 |
| bm25s + bge-small, RRF | 0.733 (0.711 to 0.755) | -0.047 (-0.069 to -0.025) | 0.638 | 0.438 | 0.817 | 0.685 | 0.312 | 0.522 | 0.754 |
| MemPalace | 0.703 (0.679 to 0.726) | -0.077 (-0.101 to -0.055) | 0.574 | 0.448 | 0.792 | 0.660 | 0.287 | 0.507 | 0.722 |
| MemPalace, every turn with date and speaker | 0.705 (0.682 to 0.728) | -0.075 (-0.099 to -0.052) | 0.535 | 0.438 | 0.805 | 0.673 | 0.307 | 0.507 | 0.725 |
| LongMemory + nomic-embed-text | 0.676 (0.653 to 0.699) | -0.104 (-0.129 to -0.079) | 0.528 | 0.406 | 0.765 | 0.654 | 0.348 | 0.486 | 0.693 |
| LongMemory + nomic-embed-text, every turn with date and speaker | 0.678 (0.655 to 0.701) | -0.102 (-0.125 to -0.077) | 0.553 | 0.438 | 0.749 | 0.673 | 0.316 | 0.486 | 0.696 |
| Basic Memory | 0.630 (0.606 to 0.653) | -0.150 (-0.175 to -0.125) | 0.422 | 0.396 | 0.735 | 0.607 | 0.327 | 0.441 | 0.651 |
| Basic Memory, every turn with date and speaker | 0.619 (0.595 to 0.644) | -0.160 (-0.186 to -0.134) | 0.436 | 0.365 | 0.722 | 0.589 | 0.399 | 0.449 | 0.642 |
| plain FTS5 | 0.627 (0.602 to 0.651) | -0.153 (-0.178 to -0.129) | 0.457 | 0.375 | 0.718 | 0.611 | 0.343 | 0.452 | 0.646 |
| qmd | 0.480 (0.456 to 0.505) | -0.300 (-0.328 to -0.273) | 0.369 | 0.323 | 0.532 | 0.489 | 0.509 | 0.319 | 0.497 |
| qmd, every turn with date and speaker | 0.472 (0.448 to 0.497) | -0.308 (-0.336 to -0.280) | 0.372 | 0.323 | 0.518 | 0.483 | 0.567 | 0.324 | 0.487 |
| the marked evidence | 0.874 (0.858 to 0.890) | +0.094 (+0.072 to +0.116) | 0.851 | 0.573 | 0.914 | 0.879 | 0.235 | 0.632 | 0.888 |
| no context | 0.032 (0.023 to 0.041) | -0.748 (-0.769 to -0.726) | 0.025 | 0.125 | 0.033 | 0.006 | 0.919 | 0.023 | 0.033 |

<!-- locomo-answers: end -->

By halves, the released version minus mem0 is +0.033 (+0.004 to +0.063) on the test half and -0.019 (-0.048 to +0.010)
on the development half, on which the settings of memoryd were chosen.

`without wrong keys` leaves out the questions whose expected answer is wrong or doubtful according to an
[independent audit](https://github.com/dial481/locomo-audit). `word F1` is the metric of the paper of LoCoMo.

The usual judge is generous: one item of a list can be enough. The same answers judged by `gpt-4o-2024-08-06` with the
prompt of LongMemEval, for which a part is not enough:

<!-- strict: begin -->

| system | accuracy, stricter judge | minus mem0 | multi-hop | open-domain | single-hop | temporal |
|---|---:|---:|---:|---:|---:|---:|
| mem0 | 0.610 (0.586 to 0.634) | +0.000 (+0.000 to +0.000) | 0.312 | 0.406 | 0.656 | 0.813 |
| memoryd + bge-small (release) | 0.607 (0.584 to 0.632) | -0.003 (-0.025 to +0.019) | 0.312 | 0.344 | 0.671 | 0.779 |
| second version + bge-small + reranker | 0.610 (0.587 to 0.634) | +0.000 (-0.022 to +0.021) | 0.351 | 0.375 | 0.662 | 0.773 |
| second version + bge-small | 0.595 (0.571 to 0.619) | -0.016 (-0.038 to +0.006) | 0.287 | 0.333 | 0.658 | 0.779 |
| second version, words only | 0.560 (0.536 to 0.585) | -0.050 (-0.073 to -0.029) | 0.252 | 0.354 | 0.618 | 0.741 |
| first version + bge-small + reranker | 0.585 (0.561 to 0.610) | -0.025 (-0.049 to -0.002) | 0.330 | 0.365 | 0.647 | 0.713 |
| first version + bge-small | 0.571 (0.546 to 0.595) | -0.040 (-0.062 to -0.018) | 0.284 | 0.375 | 0.636 | 0.710 |
| memoryd before the rework | 0.501 (0.477 to 0.527) | -0.109 (-0.132 to -0.086) | 0.241 | 0.333 | 0.545 | 0.667 |
| bm25s + bge-small, RRF | 0.549 (0.524 to 0.573) | -0.062 (-0.085 to -0.040) | 0.273 | 0.344 | 0.622 | 0.660 |

On 400 random answers of all systems the two judges agree on 0.825. Only the usual one says correct for 0.172, only the
stricter one for 0.003.

<!-- strict: end -->

`answers_report.py locomo <systems> --audit 30` prints 30 random answers with question, expected answer and verdict, to
be checked by hand. They are not in this repository, because the licence of LoCoMo excludes commercial use.

### LongMemEval

<!-- longmemeval-answers: begin -->

| system | accuracy | minus mem0 | knowledge-update | multi-session | single-session-assistant | single-session-preference | single-session-user | temporal-reasoning |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mem0 | 0.776 (0.694 to 0.857) | - | 0.909 | 0.767 | 1.000 | 0.333 | 0.833 | 0.655 |
| second version + bge-small + reranker | 0.806 (0.724 to 0.878) | +0.031 (-0.041 to +0.102) | 0.909 | 0.733 | 0.923 | 0.667 | 0.917 | 0.759 |
| second version + bge-small | 0.755 (0.663 to 0.837) | -0.020 (-0.092 to +0.061) | 0.909 | 0.567 | 0.923 | 0.667 | 0.917 | 0.759 |
| second version, words only | 0.704 (0.612 to 0.786) | -0.071 (-0.153 to +0.010) | 0.909 | 0.500 | 0.846 | 0.000 | 1.000 | 0.724 |
| second version + bge-small + reranker, common format | 0.796 (0.714 to 0.878) | +0.020 (-0.051 to +0.092) | 0.909 | 0.733 | 0.923 | 0.667 | 0.917 | 0.724 |
| second version + bge-small, common format | 0.714 (0.622 to 0.796) | -0.061 (-0.143 to +0.020) | 0.909 | 0.567 | 1.000 | 0.667 | 0.917 | 0.586 |
| second version, words only, common format | 0.684 (0.592 to 0.765) | -0.092 (-0.184 to +0.000) | 0.909 | 0.533 | 0.846 | 0.333 | 1.000 | 0.586 |
| first version + bge-small + reranker, common format | 0.786 (0.704 to 0.867) | +0.010 (-0.061 to +0.082) | 0.909 | 0.733 | 0.923 | 0.667 | 0.917 | 0.690 |
| first version + bge-small, common format | 0.714 (0.622 to 0.796) | -0.061 (-0.143 to +0.020) | 0.909 | 0.533 | 1.000 | 0.667 | 0.917 | 0.621 |
| first version, words only, common format | 0.622 (0.531 to 0.714) | -0.153 (-0.245 to -0.061) | 0.909 | 0.433 | 0.846 | 0.000 | 0.917 | 0.552 |
| memoryd before the rework | 0.592 (0.500 to 0.684) | -0.184 (-0.276 to -0.092) | 0.909 | 0.367 | 0.846 | 0.333 | 0.833 | 0.517 |
| LongMemory + nomic-embed-text | 0.724 (0.633 to 0.806) | -0.051 (-0.133 to +0.031) | 0.909 | 0.700 | 0.769 | 0.667 | 0.833 | 0.621 |
| plain FTS5 | 0.622 (0.520 to 0.714) | -0.153 (-0.255 to -0.061) | 0.909 | 0.333 | 0.923 | 0.333 | 0.917 | 0.586 |
| MemPalace | 0.602 (0.510 to 0.694) | -0.173 (-0.276 to -0.082) | 0.636 | 0.367 | 0.923 | 0.667 | 0.833 | 0.586 |
| bm25s + bge-small, RRF | 0.582 (0.480 to 0.673) | -0.194 (-0.296 to -0.092) | 0.727 | 0.367 | 0.923 | 0.667 | 0.917 | 0.448 |
| Basic Memory | 0.551 (0.449 to 0.643) | -0.224 (-0.327 to -0.133) | 0.455 | 0.400 | 0.923 | 0.333 | 0.750 | 0.517 |
| the marked evidence | 0.898 (0.837 to 0.949) | +0.122 (+0.031 to +0.214) | 0.909 | 0.900 | 0.923 | 0.667 | 0.917 | 0.897 |

<!-- longmemeval-answers: end -->

With 98 questions only large differences mean something, as the intervals show.

### What writing costs mem0

<!-- writing: begin -->

|  | model calls | tokens in, M | of these cached, M | tokens out, M | dollars | seconds, summed | memories | messages not stored |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| mem0, LoCoMo | 5,882 | 51.4 | 44.7 | 1.7 | 1.90 | 19,370 | 5,096 | 0 |
| mem0, LongMemEval-S (cleaned) | 25,134 | 252.1 | 191.3 | 11.3 | 12.42 | 97,486 | 57,187 | 4 |

<!-- writing: end -->

The seconds of LongMemEval are too low, because part of the calls came from a cache after an interrupted first attempt.
The messages that were not stored are pairs with more than 8192 tokens, which its embedding call refuses. A call that
stores nothing is not counted as an error: mem0 returns the same empty list when the model found nothing worth keeping
and when its reply [could not be parsed](https://github.com/mem0ai/mem0/blob/v2.2.1/mem0/memory/main.py#L973-L991). All
other systems here store without a language model.

## Time and space

LoCoMo, ten conversations with 5882 turns, one system after the other, on an Apple M5 Ultra with 30 cores and 96 GiB,
macOS 27.2.1, with no other benchmark running. The rows "before the rework" are older and were measured under load.
mem0 has no row, because its times are mostly those of a hosted service.

Storing and searching include the embedding model, which ran on the GPU for the neutral baselines, LongMemory and qmd.
Where it ran for MemPalace and Basic Memory was not recorded. memoryd ran with vectors that had been computed before, so
its cells are sums: the time measured without the model, and the time of the model on the CPU, from [a separate
measurement](benchmarks.md#configuration). There one question took 15.3 ms on one thread (median), and passages were
embedded at 213 a second on 20 threads; 27.7 s is the time for 5882 passages at that rate. No 95th percentile was
recorded for embedding a question, so that column has only the search. With words only there is nothing to embed.

<!-- cost: begin -->

| system | version | store, s | disk, MB | not stored | query p50, ms | query p95, ms | embedding on |
|---|---:|---:|---:|---:|---:|---:|---:|
| memoryd + bge-small | 0.1.0 | 0.2 + 27.7 = 27.9 | 48 | 0 | 0.9 + 15.3 = 16.2 | 1.2 without the question | CPU |
| memoryd, words only | 0.1.0 | 0.2 | 34 | 0 | 0.7 | 1.0 | none |
| memoryd + bge-small + reranker | 0.1.0 | 0.2 + 27.7 = 27.9 | 48 | 0 | 88.4 + 15.3 = 103.7 | 93.2 without the question | CPU |
| memoryd before the rework | 0.1.0 | 0.3 | 33 | 0 | 0.4 | 0.7 | none |
| memoryd before the rework + bge-small | 0.1.0 | 0.3 + 27.7 = 27.9 | 58 | 0 | 0.7 + 15.3 = 16.0 | 24.7 without the question | CPU |
| plain FTS5 | 0.1.0 | 0.1 | 12 | 0 | 0.4 | 0.8 | none |
| bm25s | 0.3.17 | 0.1 | 2 | 0 | 0.1 | 0.2 | none |
| bge-small in Chroma | 1.5.9 | 2.3 | 23 | 0 | 4.2 | 4.8 | GPU |
| bm25s + bge-small, RRF | as above | 2.4 | 25 | 0 | 4.4 | 5.0 | GPU |
| MemPalace | 3.12.0 | 19.0 | 32 | 0 | 8.3 | 8.8 | not recorded |
| LongMemory, built-in hashing | 2.1.6 | 8.2 | 125 | 0 | 20.8 | 24.7 | none |
| LongMemory + nomic-embed-text | 2.1.6 | 59.9 | 365 | 0 | 32.7 | 56.8 | GPU |
| qmd | 2.9.0 | 9.5 | 76 | 0 | 950.6 | 2880.0 | GPU |
| qmd without expansion and reranker | 2.9.0 | 9.5 | 76 | 0 | 11.1 | 18.4 | GPU |
| Basic Memory | 1.1.0 | 65.8 | 32 | 0 | 19.4 | 20.5 | not recorded |

<!-- cost: end -->

With a million passages of generated text, memoryd takes 34.7 ms for a short query (median), and plain FTS5 311 ms. With
a vector it is 47.9 ms, or 63.2 ms with the 15.3 ms to embed the question on the CPU; with the reranker 255 ms, or 270
ms with the embedding. FTS5 stores 24,300 passages a second and memoryd 10,300, without vectors. The whole table is in
[benchmarks.md](benchmarks.md#speed).

## Where memoryd loses

**Without vectors.** In the development half of LoCoMo 242 of 1192 evidence turns share no word with their question,
apart from stop words. A search that only matches words cannot find them, except beside another hit; bm25s and bge-small
together have 53 of them in the first 4000 characters. That is why the row "words only" is behind. The remedy exists:
the command line tool has models behind the feature `models`, and the library accepts any model through a trait.

**Dates.** On temporal questions of LoCoMo mem0 has 0.813 and memoryd 0.801, with the stricter judge 0.813 and 0.779.
mem0 writes a calendar date into a memory where the turn only names a weekday or says "yesterday". Writing resolved
dates into the text for the prompt closed most of that gap, as the two rows of the second version with bge-small show in
the column `temporal`. What remains are turns that do not say what they are about, and expressions that memoryd leaves
as they are because they could mean different days.

**Questions that assume something false.** For the adversarial questions of LoCoMo the answering model should say that
there is no answer. With the memories of mem0 it does so for 0.496 of them, with memoryd for 0.321. Before the rework
memoryd had 0.388; it now returns more. The preference for the speaker a question names was meant to help and did not
change the share. Even with the marked evidence the answering model declines only 0.235, so most of the problem lies
with that model. A caller can set a minimum confidence (`Query::min_confidence`); its effect on the answers was not
measured.

**Turns that do not name their subject.** Some questions of LoCoMo ask how two people met or who somebody is, and the
turn with the answer only says "we" or "she". It shares neither a name nor the relationship with the question. mem0
writes both into the memory. Returning the turns beside a hit helps with that; memoryd does not rewrite what it stores.

**Open questions about a person.** On the open-domain questions of LoCoMo mem0 has 0.521 and memoryd 0.438. There are
only 96, and even the marked evidence is not enough for many of them.

**Time of a search with vectors.** The search itself takes about a millisecond on LoCoMo. With the question embedded on
the CPU it takes 16.2 ms, longer than the fused baseline (4.4 ms, embedding on the GPU) and MemPalace (8.3 ms), and a
little less than Basic Memory (19.4 ms). bm25s and plain FTS5 are faster on stores this small, also by words alone.

**Storing.** Plain FTS5 stores more than twice as fast, and its file is smaller. With vectors, embedding takes most of
the time: about 28 s for the turns of LoCoMo on the CPU, against 2.4 s for the fused baseline on the GPU.

Where the difference to mem0 came from was counted for the version before the rework: 213 single-hop and temporal
questions were answered correctly only with the memories of mem0, and 61 only with memoryd. For 143 of the 213 at least
one evidence turn was not retrieved, for 13 one was cut off by the budget, and for 57 all of them were in the text. In
22 of these 57 a relative date was left to the answering model. A [script](../bench/compare/losses.py) assigns the
classes from the marked evidence; [its output](../bench/results/compare-2026-12-24/losses.json) has these counts and
those for the turns without a common word.

## Where memoryd wins

- **Evidence in little space.** With bge-small it returns more of the evidence in 4000 characters than every other
  system that ran on all questions, on both benchmarks.
- **Questions with several pieces.** The second version with the reranker reached 0.684 on the multi-hop questions of
  LoCoMo, against 0.631 with mem0 and at most 0.638 with the other systems. Whether that is chance was not tested.
- **Writing without a language model**, compared with mem0. The other systems here do not need one either.
- **Search by words in large stores**, compared with plain FTS5: a median of 34.7 ms against 311 ms for a question of
  three words in a million passages of generated text. The other systems were not measured at that size.

## What would help next

In the order of what it promises for its size. Only the first is measured.

1. **Vectors wherever an installation can have them.** The difference between the rows "words only" and "+ bge-small".
   It needs no new code.
2. **A line for the answering model when nothing fits well**, based on the existing confidence. Aims at the adversarial
   questions, the largest gap that is left. To confirm: the same questions with and without that line in the prompt.
3. **More of the conversation around a hit** whose text begins with "it" or "we". Aims at turns that do not name their
   subject. To confirm: how much of the evidence of the 143 questions above comes back.
4. **A second search with words from the first results.** Aims at multi-hop questions, where many answers are still
   missing with the reranker.

## Reproduce

`bench/compare/README.md` has the environments and the adapters. In short:

```console
$ cargo run --release -p memoryd-bench --features dense -- fetch longmemeval locomo models
$ cargo run --release -p memoryd-bench --features dense -- export
$ cargo run --release -p memoryd-bench --features dense -- own locomo --label release-bge --model bge
$ python bench/compare/mempalace_adapter.py locomo
$ python bench/compare/answers.py locomo release-bge:library mem0
$ python bench/compare/tables.py bench/results/compare-2026-12-24 --collect
```

`tables.py` expects the labels in its list `NAMES`; the older versions of memoryd have to be built from their commits.

The answers and mem0 need an API key of OpenAI of your own in `OPENAI_API_KEY`. The price list in
`bench/compare/hosted.py` is that of the day. Everything for this page cost $35.36: $16.04 for storing both benchmarks
with mem0 and the rest for answers and verdicts ([ledger](../bench/results/compare-2026-12-24/spending.json)). One
system on all questions of LoCoMo costs about $0.50. The sum includes discarded runs:

- three runs on LoCoMo without any context in the prompt, because of a mistake in the prompt. They cost $0.29, a figure
  noted by hand during the run that no committed file contains;
- a first attempt to store LongMemEval with mem0 that ran into the rate limit of the account and lost messages. All
  histories were stored again from the start. It cost $1.71, the difference between the ledger ($14.13) and the final
  run ($12.42).

The script stops at the limit in `SPENDING_LIMIT`. Every response is kept in the cache, so a repeated run costs
nothing. Hosted models can change, so accuracies can differ when they are measured again.

The searches of memoryd, bm25s, LongMemory and plain FTS5 give the same results in every run. Chroma, MemPalace, Basic
Memory and qmd with its models do not quite: their index or their models on the GPU vary a little.

The JSON files behind the tables are in
[`bench/results/compare-2026-12-24/`](../bench/results/compare-2026-12-24/README.md).
