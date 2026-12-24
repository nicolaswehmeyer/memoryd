# Benchmarks

What memoryd finds, how fast it is, and how to repeat both. Every number below was written by `memoryd-bench`, the crate
in `bench/`, together with the commit, the settings and the machine.

## Findings

On the half of the questions that was not used for tuning, against plain FTS5 over raw turns:

- **LoCoMo: the evidence comes back more often.** The first ten turns hold 0.606 of it instead of 0.486, and all
  evidence sessions are among the first five for 0.782 of the questions instead of 0.686.
- **LongMemEval: no measurable gain in the order of turns.** Share@10 is 0.775 against 0.770 and nDCG@10 is 0.633
  against 0.641; both intervals include zero. Sessions are found more often (all@5 0.876 against 0.828), and 4000
  characters hold more of the evidence (0.718 against 0.666).
- **Recency adds nothing** on either benchmark. No recall, MRR or nDCG differs by more than 0.005 with and without it.
- **The graph** finds all evidence sessions of LoCoMo a little more often (all@5 0.800 against 0.782) and changes
  nothing for turns. All it knows here is who spoke in which session. What stated facts are worth, neither benchmark can
  say; only the invented corpus in `tests/fixtures/graph` has some.
- **Vectors add little.** The static model raises share@10 on LongMemEval by 0.019 and lowers it on LoCoMo by 0.004. The
  small transformer has no measurable effect on either. With vectors alone, LoCoMo falls far below plain FTS5. Vectors
  are used only when a caller supplies them, and by default they only reorder what words found, with a quarter of the
  weight.
- **memoryd stores more slowly than plain FTS5** and its files are larger, see [Speed](#speed).

## What is measured

Whether a search returns the text that holds the answer. Not whether a model then answers correctly.

| benchmark | content | questions | licence | revision |
|---|---|---|---|---|
| [LongMemEval](https://github.com/xiaowu0162/LongMemEval), cleaned S variant | one history of about 48 sessions per question, between a user and an assistant | 500, of which 30 have no answer in the history | MIT | dataset `98d7416c24c7` |
| [LoCoMo](https://github.com/snap-research/locomo) | 10 conversations between two people, 19 to 32 sessions each | 1986, of which 446 are adversarial | CC BY-NC 4.0, no commercial use | repository `3eb6f2c585f5` |
| fixtures in `tests/fixtures` | invented notes and conversations; `mixed` has long notes among short turns | 110 and 30, of which 30 and 8 have no answer | that of this repository | |

The datasets are downloaded, compared with a SHA-256 checksum in `bench/src/fetch.rs`, and never committed.

## Reproduce

From the root of a clean checkout, with a Rust toolchain:

```console
$ cargo run --release -p memoryd-bench --features dense -- fetch longmemeval locomo models
$ cargo run --release -p memoryd-bench --features dense -- run --dense
```

Without `--features dense`, `models` and `--dense` the arms with vectors are left out. The first run computes the
vectors of the transformer, which takes about ten minutes on the machine below and longer on a smaller one, and keeps
them in the cache. The other commands:

- `run --untuned bench/untuned-settings.json` also measures the settings from before the tuning.
- `tune --dense --start bench/untuned-settings.json` repeats the search for the constants and records every setting it
  tried in `tuning.json`.
- `fixtures --untuned bench/untuned-settings.json` compares old and new defaults on the corpora in `tests/fixtures`.
- `speed` measures generated text of 10,000, 100,000 and 1,000,000 passages.
- `report <folder>` prints the tables of a results folder; `--into docs/benchmarks.md` writes them into this file.

Results are written to `bench/results/<date>-<commit>/`. The JSON files hold everything the tables show.
`questions.jsonl` has the metrics of every single question and is not committed. Apart from the times, a run gives the
same numbers again. A folder can hold files from more than one commit: in the committed one, `speed.json` and
`tuning.json` are from commit `d542534a1f` and not from the commit in the name of the folder. Their tables name it too.

## Setup

- **Ingest.** Every history gets a new store. A session is a conversation, a message a turn. Sessions are stored in the
  order of their dates. All turns have the time of their session, because the datasets give no other. Source ids are
  numbers; the ids of LongMemEval would show which sessions hold the evidence.
- **LoCoMo** turns have the speaker as author. The caption of a shared picture is part of the text, as in the retrieval
  code of the benchmark.
- **Split.** A question belongs to the development half if the first byte of the SHA-256 of its id is below 128, else to
  the test half. A question of LongMemEval and its variant without an answer (`_abs`) are in the same half. Constants
  are chosen on the development half. The questions of one LoCoMo conversation are in both halves, so the halves share
  text, but not questions.

### Arms

- **FTS5 baseline**: raw turns in an SQLite FTS5 table with the default tokenizer and the default `bm25()`. The words of
  the question are joined by `OR`. No stemming, no stop words, no gate. It does not use the library.
- **lexical**, **lexical + recency**: the channels of the library with its default settings.
- **lexical + recency + graph**, LoCoMo only: every speaker is an entity, every session an entity named by its date, and
  every turn an observation that its speaker took part in the session. That is all the dataset states. No model invents
  facts.
- **lexical + recency + static** and **static only**: vectors of
  [potion-retrieval-32M](https://huggingface.co/minishlab/potion-retrieval-32M) (MIT, revision `6fc8051fab2a`, 512
  dimensions), which averages one vector for each word.
- **lexical + recency + transformer** and **transformer only**: vectors of
  [snowflake-arctic-embed-xs](https://huggingface.co/Snowflake/snowflake-arctic-embed-xs) (Apache-2.0, revision
  `d8c86521100d`, 384 dimensions), six layers and 22 million parameters. Larger models are untested.

With words and vectors together, a vector only changes the order of what words found; that is the default of the
library. With vectors alone there is no gate, so these arms always return something.

The graph arm does not apply to LongMemEval. Its speakers are only `user` and `assistant`, which no question names, so
the graph would have nothing to link.

### Metrics

A search returns turns in order; the sessions are ranked by their best turn. A turn counts as found if any piece of it
was returned. Rankings are taken 50 deep and without a budget, with the gate of `Mode::Ask` in place.

- **any@k, all@k**: whether any, or all, of the evidence is among the first k. These are `recall_any` and `recall_all`
  of the LongMemEval code, whose summary prints `recall_all`.
- **share@k**: the share of the evidence among the first k. This is the recall of the LoCoMo code.
- **MRR**: one divided by the rank of the first evidence, 0 if it is not among the first 50.
- **nDCG@10**: gain 1 for evidence, discount `1 / log2(rank + 1)`, divided by the best possible value.
- **ask, inject**: a search with the default limit of 10 hits and budget of 4000 characters. `any` and `share` are the
  evidence turns in the result, `characters` its size, `nothing` how often it was empty.
- **foreign nothing**: how often a question about another history of the same benchmark returns nothing.

Differences to the original code of the benchmarks:

- LongMemEval ranks only the turns of the user and leaves out questions whose evidence is in a turn of the assistant.
  Here all turns are stored and ranked, as an application would, and those questions count.
- LongMemEval's nDCG does not discount the second rank, and its session ranking counts a session once per turn. Here the
  usual discount is used and a session counts once.
- LoCoMo counts questions without evidence labels as found. Here they are left out of recall. Labels with several ids in
  one string are taken apart; labels that name no turn are dropped and counted.
- Adversarial questions of LoCoMo ask about something that was said, but attribute it to the wrong person. They have
  evidence and are listed as a type of their own, but are not part of `all answerable`.
- The 30 questions of LongMemEval without an answer are left out of recall, as in the original.

## Tuning

`bench/src/tune.rs` changes one constant at a time to a value of a fixed grid, judged on the development half, and
repeats that until nothing changes. `k` and the weight of the vectors are tried in pairs. A value is taken only if the
mean over both benchmarks rises by 0.002 or more, neither benchmark loses more than 0.002, and each fixture loses at
most one question. Of values within 0.001 of the best, the closest to the current one is taken. The settings before are
in `bench/untuned-settings.json`.

| constant | before | after | evidence |
|---|---:|---:|---|
| `Query::DEFAULT_PER_SOURCE` | 2 | 8 | share of the evidence in 4000 characters, both benchmarks |
| `Tuning::min_prefix_chars` | 4 | 6 | nDCG@10 of turns, both benchmarks; no prefixes at all is as good within 0.001 |
| `Tuning::saturation` | 1.2 | 0.9 | nDCG@10 of turns, both benchmarks and two more questions of the fixture |
| `Fusion::DEFAULT_K` | 60 | 5 | nDCG@10 with and without vectors, together with the next one |
| `ChannelWeights::DEFAULT.dense` | 1.0 | 0.25 | as above; more weight helps LongMemEval and hurts LoCoMo |
| `Tuning::evidence_terms` | 3 | 6 | questions found and unrelated ones kept out |
| `Tuning::ask_gate` | 0.25 | 0.15 | the highest gate that costs at most 0.01 of the questions found on any corpus |
| `Tuning::inject_gate` | 0.6 | 0.75 | the lowest that keeps 95% of unrelated questions silent on every corpus |
| `Tuning::inject_min_terms` | 2 | 1 | with that gate, a second term only loses answers |

Tried and left alone: `length_penalty`, `common_term_share`, `max_query_terms`, `prefix_weight`, `columns.exact`,
`columns.author`, the passage sizes, and the weights of the graph and of recency. Not tried: the weights of titles and
headings, because neither benchmark has any, and the constants that bound the work of a search.

**`per_source` and `k` rest on two conversational benchmarks alone.** The fixtures, which have documents, give the same
numbers with the old and the new values, so they neither contradict nor confirm them. These two are the first to check
again when a benchmark with many documents is added.

**The length penalty is a stalemate.** LongMemEval, with its long turns, prefers more of it and LoCoMo, with its short
ones, less. The default stays where it was.

**A threshold for vectors alone** (`ask_similarity`, `inject_similarity`) is not set by default. For asking, none was
better than having none, with either model. For injecting, 0.6 with the static model and 0.75 with the transformer find
more questions on LongMemEval, none on LoCoMo, and still keep 95% of the unrelated ones silent.

### What injection trades

`Mode::Inject` adds text nobody asked for, so a wrong text costs more than a missing one. The gate is the point with the
most questions found among those that return nothing for at least 95% of the unrelated questions, on both benchmarks and
both fixtures. The table for `Mode::Inject` under [Tuning, development half](#tuning-development-half) is the whole
curve. At the chosen gate the first piece of evidence comes back for about a third of the questions of LongMemEval and a
fifth of those of LoCoMo. A gate of 0.45 would find about twice as many, and bring up something for a third of the
unrelated questions of LongMemEval.

The same 95% cannot be reached for the benchmarks' own unanswerable questions, at any gate. They are close to something
that was said: LongMemEval stops at 0.933, which is 14 of 15, and LoCoMo at 0.831, or 0.879 with three terms required.

### What was seen before

The harness was built on an earlier version of the library, and the tables of the test half were seen in those trial
runs. What changed afterwards: the library's evidence, gates and graph channel were rewritten; the cap per source moved
to the front of the tuning, because it limits what the ranking can reach; passage sizes got an objective that includes
the budget; a tie goes to the closer value; grids were narrowed for `common_term_share`, `evidence_terms` and
`per_source`, for the reasons in `decisions.md`; and injection got its rule. These changes were made on development
numbers and on what the constants mean, but the test half was not unseen. The final settings ran on it twice, because
the arms with vectors alone had a mistake in the search with a budget. All other metrics were identical in both runs.

## Where memoryd is weak

- **Questions that need several pieces.** Multi-hop questions of LoCoMo get a third of their evidence into the first ten
  turns, open-domain ones a quarter.
- **Questions that share no words with the answer.** Preference questions of LongMemEval have the lowest nDCG@10 of all
  types there, 0.299. This is where vectors help most, 0.398 with the static model, but there are only 19 of these
  questions.
- **Order on long turns.** On LongMemEval plain FTS5 puts evidence first slightly more often.
- **Asking is lenient.** `Mode::Ask` returned something for every unrelated question of LongMemEval and for most of
  LoCoMo, and for every unanswerable one. An agent has to judge what it gets, or set `min_evidence`.
- **Injecting is quiet.** It misses most of what asking finds.
- **Names in a conversation of two.** The author of a turn is searched, but a name that is in more than a quarter of all
  turns is dropped as a common word. Between two people that is every name, so the weight of the column made no
  difference.
- **Common words are slow in large stores.** With a million passages the slowest short queries take about ten times the
  median.

## What these numbers are not

- **Not question-answering accuracy.** No model reads the hits and no judge grades an answer. Finding the evidence is
  necessary for a correct answer, not sufficient.
- **Not comparable with numbers other projects publish.** Most of those are answer accuracy, which depends on the
  answering model, the judge and the prompt. Where recall is published, the unit (session or turn), the definition (any,
  all or share), the turns that are indexed and the version of the dataset differ. The baseline here ran in the same
  harness and is the only fair comparison on this page.
- **Not a statement about other data.** Both benchmarks are English chats, largely written by models. The fixtures are
  small and invented.
- **Narrower than the intervals suggest on LoCoMo.** Its questions come from ten conversations, and the bootstrap treats
  them as independent.
- **Not a full measure of long turns.** A turn counts as found with any of its pieces, which need not be the one with
  the answer.

## Results

`current` are the defaults of the library, `untuned` those before the tuning, `fixed` has no settings. In the tables of
gates, `foreign` are questions about other histories, and for the fixtures their own questions without an answer.

Speed is measured on invented words whose frequencies follow Zipf's law, in documents of ten paragraphs of 110 words.
Short queries have 3 words and long ones 20, drawn like the text, 200 of each. The vectors are random and have 384
dimensions. The baseline joins all words by `OR`, so it reads the lists of common words, which memoryd drops.

<!-- results: begin -->

### Configuration

- Commit: `8c368b13d5`, sources `d9acae1cc99cf022`
- Date: 2026-12-24
- Machine: Apple M5 Ultra, 30 cores, 96 GiB, macOS 27.2.1
- Compiler: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)

<details><summary>Settings: current</summary>

```json
{
  "tuning": {
    "passages": {
      "tail": 200,
      "target_min": 400,
      "target_max": 900,
      "max": 1300
    },
    "columns": {
      "title": 4.0,
      "heading": 3.0,
      "body": 1.0,
      "exact": 2.0,
      "author": 1.0
    },
    "saturation": 0.9,
    "length_penalty": 0.75,
    "common_term_share": 0.25,
    "max_query_terms": 12,
    "max_matches": 200000,
    "min_prefix_chars": 6,
    "prefix_weight": 0.5,
    "min_collection": 100,
    "evidence_terms": 6,
    "ask_gate": 0.15,
    "inject_gate": 0.75,
    "inject_min_terms": 1,
    "ask_similarity": null,
    "inject_similarity": null,
    "candidates": 100,
    "candidates_per_source": 10,
    "graph_edges": 8
  },
  "per_source": 8,
  "rrf_k": 5.0,
  "weights": {
    "lexical": 1.0,
    "dense": 0.25,
    "graph": 0.5,
    "recency": 0.05
  }
}
```

</details>

<details><summary>Settings: untuned</summary>

```json
{
  "tuning": {
    "passages": {
      "tail": 200,
      "target_min": 400,
      "target_max": 900,
      "max": 1300
    },
    "columns": {
      "title": 4.0,
      "heading": 3.0,
      "body": 1.0,
      "exact": 2.0,
      "author": 1.0
    },
    "saturation": 1.2,
    "length_penalty": 0.75,
    "common_term_share": 0.25,
    "max_query_terms": 12,
    "max_matches": 200000,
    "min_prefix_chars": 4,
    "prefix_weight": 0.5,
    "min_collection": 100,
    "evidence_terms": 3,
    "ask_gate": 0.25,
    "inject_gate": 0.6,
    "inject_min_terms": 2,
    "ask_similarity": null,
    "inject_similarity": null,
    "candidates": 100,
    "candidates_per_source": 10,
    "graph_edges": 8
  },
  "per_source": 2,
  "rrf_k": 60.0,
  "weights": {
    "lexical": 1.0,
    "dense": 1.0,
    "graph": 0.5,
    "recency": 0.05
  }
}
```

</details>

Embedding models, on passages of at most 900 characters.

| model | threads | passages/s | question, ms |
|---|---:|---:|---:|
| minishlab/potion-retrieval-32M | 30 | 740809 | 0.001 |
| Snowflake/snowflake-arctic-embed-xs | 20 | 389 | 7.934 |

### Overview, test half

LongMemEval-S (cleaned)

| arm | settings | questions | sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters |
|---|---|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.876 | 0.773 | 0.633 | 0.718 |
| lexical + recency | current | 233 | 0.876 | 0.775 | 0.633 | 0.718 |
| lexical + recency + static | current | 233 | 0.884 | 0.794 | 0.647 | 0.732 |
| static only | current | 233 | 0.910 | 0.810 | 0.631 | 0.757 |
| lexical + recency + transformer | current | 233 | 0.884 | 0.791 | 0.639 | 0.717 |
| transformer only | current | 233 | 0.888 | 0.713 | 0.524 | 0.620 |
| FTS5 baseline | fixed | 233 | 0.828 | 0.770 | 0.641 | 0.666 |

LoCoMo

| arm | settings | questions | sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters |
|---|---|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.782 | 0.606 | 0.472 | 0.606 |
| lexical + recency | current | 762 | 0.782 | 0.606 | 0.472 | 0.606 |
| lexical + recency + graph | current | 762 | 0.800 | 0.604 | 0.472 | 0.604 |
| lexical + recency + static | current | 762 | 0.776 | 0.601 | 0.467 | 0.601 |
| static only | current | 762 | 0.500 | 0.247 | 0.165 | 0.247 |
| lexical + recency + transformer | current | 762 | 0.778 | 0.608 | 0.471 | 0.608 |
| transformer only | current | 762 | 0.557 | 0.299 | 0.193 | 0.299 |
| FTS5 baseline | fixed | 762 | 0.686 | 0.486 | 0.357 | 0.486 |

### LongMemEval-S (cleaned)

500 histories, 23867 sessions, 246750 turns; 0 evidence labels name no turn.

#### sessions, test half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.897 | 0.987 | 0.288 | 0.798 | 0.876 | 0.931 | 0.942 | 0.932 | 0.921 |
| lexical + recency | current | 233 | 0.897 | 0.987 | 0.288 | 0.798 | 0.876 | 0.931 | 0.942 | 0.932 | 0.921 |
| lexical + recency + static | current | 233 | 0.914 | 0.987 | 0.296 | 0.811 | 0.884 | 0.931 | 0.947 | 0.941 | 0.927 |
| static only | current | 233 | 0.897 | 0.983 | 0.292 | 0.828 | 0.910 | 0.970 | 0.956 | 0.938 | 0.938 |
| lexical + recency + transformer | current | 233 | 0.901 | 0.987 | 0.296 | 0.824 | 0.884 | 0.931 | 0.946 | 0.935 | 0.927 |
| transformer only | current | 233 | 0.888 | 0.983 | 0.305 | 0.811 | 0.888 | 0.961 | 0.945 | 0.932 | 0.932 |
| FTS5 baseline | fixed | 233 | 0.893 | 0.957 | 0.296 | 0.781 | 0.828 | 0.910 | 0.902 | 0.923 | 0.909 |
| lexical | untuned | 233 | 0.906 | 0.983 | 0.292 | 0.807 | 0.884 | 0.927 | 0.943 | 0.936 | 0.922 |
| lexical + recency | untuned | 233 | 0.897 | 0.983 | 0.288 | 0.807 | 0.880 | 0.931 | 0.941 | 0.931 | 0.920 |
| lexical + recency + static | untuned | 233 | 0.936 | 0.979 | 0.313 | 0.828 | 0.880 | 0.936 | 0.942 | 0.956 | 0.943 |
| static only | untuned | 233 | 0.897 | 0.983 | 0.292 | 0.828 | 0.910 | 0.970 | 0.956 | 0.938 | 0.938 |
| lexical + recency + transformer | untuned | 233 | 0.906 | 0.987 | 0.305 | 0.841 | 0.897 | 0.931 | 0.953 | 0.943 | 0.937 |
| transformer only | untuned | 233 | 0.888 | 0.983 | 0.305 | 0.811 | 0.888 | 0.961 | 0.945 | 0.932 | 0.932 |

#### turns, test half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.515 | 0.833 | 0.567 | 0.678 | 0.337 | 0.579 | 0.694 | 0.773 | 0.643 | 0.633 |
| lexical + recency | current | 233 | 0.515 | 0.833 | 0.567 | 0.682 | 0.337 | 0.579 | 0.694 | 0.775 | 0.643 | 0.633 |
| lexical + recency + static | current | 233 | 0.528 | 0.824 | 0.562 | 0.700 | 0.340 | 0.587 | 0.691 | 0.794 | 0.658 | 0.647 |
| static only | current | 233 | 0.489 | 0.858 | 0.554 | 0.695 | 0.297 | 0.556 | 0.704 | 0.810 | 0.641 | 0.631 |
| lexical + recency + transformer | current | 233 | 0.506 | 0.837 | 0.554 | 0.695 | 0.332 | 0.578 | 0.689 | 0.791 | 0.644 | 0.639 |
| transformer only | current | 233 | 0.348 | 0.760 | 0.416 | 0.584 | 0.231 | 0.454 | 0.581 | 0.713 | 0.521 | 0.524 |
| FTS5 baseline | fixed | 233 | 0.541 | 0.777 | 0.567 | 0.682 | 0.354 | 0.582 | 0.669 | 0.770 | 0.658 | 0.641 |
| lexical | untuned | 233 | 0.511 | 0.760 | 0.498 | 0.528 | 0.335 | 0.563 | 0.625 | 0.655 | 0.613 | 0.579 |
| lexical + recency | untuned | 233 | 0.498 | 0.760 | 0.498 | 0.528 | 0.326 | 0.562 | 0.625 | 0.655 | 0.607 | 0.576 |
| lexical + recency + static | untuned | 233 | 0.524 | 0.798 | 0.494 | 0.498 | 0.334 | 0.585 | 0.639 | 0.652 | 0.640 | 0.590 |
| static only | untuned | 233 | 0.489 | 0.794 | 0.472 | 0.506 | 0.297 | 0.553 | 0.632 | 0.668 | 0.618 | 0.573 |
| lexical + recency + transformer | untuned | 233 | 0.442 | 0.730 | 0.438 | 0.446 | 0.287 | 0.515 | 0.578 | 0.598 | 0.563 | 0.520 |
| transformer only | untuned | 233 | 0.348 | 0.682 | 0.373 | 0.408 | 0.231 | 0.454 | 0.523 | 0.549 | 0.487 | 0.455 |

#### delivered, test half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.833 | 0.718 | 3897 | 0.000 | 0.000 | 0.373 | 580 | 0.549 | 0.983 |
| lexical + recency | current | 233 | 0.833 | 0.718 | 3899 | 0.000 | 0.000 | 0.373 | 580 | 0.549 | 0.983 |
| lexical + recency + static | current | 233 | 0.841 | 0.732 | 3896 | 0.000 | 0.000 | 0.373 | 580 | 0.549 | 0.983 |
| static only | current | 233 | 0.880 | 0.757 | 3761 | 0.000 | 0.000 | 0.880 | 3761 | 0.000 | 0.000 |
| lexical + recency + transformer | current | 233 | 0.833 | 0.717 | 3907 | 0.000 | 0.000 | 0.369 | 581 | 0.549 | 0.983 |
| transformer only | current | 233 | 0.790 | 0.620 | 3882 | 0.000 | 0.000 | 0.790 | 3882 | 0.000 | 0.000 |
| FTS5 baseline | fixed | 233 | 0.777 | 0.666 | 3982 | 0.000 | - | - | - | - | - |
| lexical | untuned | 233 | 0.785 | 0.653 | 3836 | 0.000 | 0.009 | 0.695 | 2046 | 0.077 | 0.485 |
| lexical + recency | untuned | 233 | 0.781 | 0.653 | 3834 | 0.000 | 0.009 | 0.695 | 2046 | 0.077 | 0.485 |
| lexical + recency + static | untuned | 233 | 0.807 | 0.652 | 3816 | 0.000 | 0.009 | 0.708 | 2031 | 0.077 | 0.485 |
| static only | untuned | 233 | 0.803 | 0.651 | 3614 | 0.000 | 0.000 | 0.803 | 3614 | 0.000 | 0.000 |
| lexical + recency + transformer | untuned | 233 | 0.738 | 0.592 | 3858 | 0.000 | 0.009 | 0.674 | 2051 | 0.077 | 0.485 |
| transformer only | untuned | 233 | 0.695 | 0.540 | 3611 | 0.000 | 0.000 | 0.695 | 3611 | 0.000 | 0.000 |

#### by question type, test half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | knowledge-update | 40 | 0.950 | 0.988 | 0.804 | 0.875 | 0.688 | 0.838 | 0.000 |
| lexical | multi-session | 61 | 0.754 | 0.954 | 0.513 | 0.659 | 0.522 | 0.573 | 0.000 |
| lexical | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.753 | 0.833 | 0.000 |
| lexical | single-session-preference | 19 | 0.947 | 0.947 | 0.404 | 0.447 | 0.299 | 0.430 | 0.000 |
| lexical | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.836 | 0.900 | 0.000 |
| lexical | temporal-reasoning | 59 | 0.814 | 0.933 | 0.721 | 0.804 | 0.665 | 0.739 | 0.000 |
| lexical | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency | knowledge-update | 40 | 0.950 | 0.988 | 0.804 | 0.875 | 0.688 | 0.838 | 0.000 |
| lexical + recency | multi-session | 61 | 0.754 | 0.954 | 0.513 | 0.667 | 0.525 | 0.573 | 0.000 |
| lexical + recency | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.753 | 0.833 | 0.000 |
| lexical + recency | single-session-preference | 19 | 0.947 | 0.947 | 0.404 | 0.447 | 0.299 | 0.430 | 0.000 |
| lexical + recency | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.836 | 0.900 | 0.000 |
| lexical + recency | temporal-reasoning | 59 | 0.814 | 0.933 | 0.721 | 0.804 | 0.665 | 0.739 | 0.000 |
| lexical + recency | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency + static | knowledge-update | 40 | 0.975 | 0.988 | 0.779 | 0.900 | 0.706 | 0.838 | 0.000 |
| lexical + recency + static | multi-session | 61 | 0.770 | 0.954 | 0.509 | 0.689 | 0.545 | 0.578 | 0.000 |
| lexical + recency + static | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.737 | 0.833 | 0.000 |
| lexical + recency + static | single-session-preference | 19 | 0.947 | 0.947 | 0.447 | 0.579 | 0.398 | 0.500 | 0.000 |
| lexical + recency + static | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.825 | 0.900 | 0.000 |
| lexical + recency + static | temporal-reasoning | 59 | 0.814 | 0.933 | 0.716 | 0.798 | 0.667 | 0.770 | 0.000 |
| lexical + recency + static | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| static only | knowledge-update | 40 | 0.950 | 0.988 | 0.792 | 0.875 | 0.657 | 0.863 | 0.000 |
| static only | multi-session | 61 | 0.869 | 0.984 | 0.620 | 0.754 | 0.600 | 0.673 | 0.000 |
| static only | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.626 | 0.833 | 0.000 |
| static only | single-session-preference | 19 | 0.947 | 1.000 | 0.491 | 0.675 | 0.421 | 0.596 | 0.000 |
| static only | single-session-user | 30 | 1.000 | 1.000 | 0.833 | 0.933 | 0.761 | 0.900 | 0.000 |
| static only | temporal-reasoning | 59 | 0.831 | 0.974 | 0.682 | 0.795 | 0.650 | 0.721 | 0.000 |
| static only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency + transformer | knowledge-update | 40 | 0.975 | 0.988 | 0.767 | 0.900 | 0.700 | 0.812 | 0.000 |
| lexical + recency + transformer | multi-session | 61 | 0.770 | 0.957 | 0.523 | 0.675 | 0.526 | 0.573 | 0.000 |
| lexical + recency + transformer | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.750 | 0.833 | 0.000 |
| lexical + recency + transformer | single-session-preference | 19 | 0.947 | 0.947 | 0.430 | 0.605 | 0.377 | 0.430 | 0.000 |
| lexical + recency + transformer | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.820 | 0.900 | 0.000 |
| lexical + recency + transformer | temporal-reasoning | 59 | 0.814 | 0.933 | 0.707 | 0.790 | 0.662 | 0.753 | 0.000 |
| lexical + recency + transformer | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| transformer only | knowledge-update | 40 | 0.975 | 1.000 | 0.613 | 0.879 | 0.552 | 0.667 | 0.000 |
| transformer only | multi-session | 61 | 0.820 | 0.980 | 0.496 | 0.638 | 0.483 | 0.528 | 0.000 |
| transformer only | single-session-assistant | 24 | 1.000 | 1.000 | 0.875 | 0.958 | 0.777 | 0.917 | 0.000 |
| transformer only | single-session-preference | 19 | 1.000 | 1.000 | 0.500 | 0.632 | 0.396 | 0.561 | 0.000 |
| transformer only | single-session-user | 30 | 0.967 | 1.000 | 0.750 | 0.783 | 0.653 | 0.750 | 0.000 |
| transformer only | temporal-reasoning | 59 | 0.780 | 0.949 | 0.469 | 0.569 | 0.421 | 0.514 | 0.000 |
| transformer only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| FTS5 baseline | knowledge-update | 40 | 0.950 | 0.988 | 0.779 | 0.850 | 0.689 | 0.775 | 0.000 |
| FTS5 baseline | multi-session | 61 | 0.672 | 0.932 | 0.478 | 0.645 | 0.511 | 0.474 | 0.000 |
| FTS5 baseline | single-session-assistant | 24 | 1.000 | 1.000 | 0.792 | 0.833 | 0.767 | 0.833 | 0.000 |
| FTS5 baseline | single-session-preference | 19 | 0.789 | 0.895 | 0.360 | 0.439 | 0.292 | 0.377 | 0.000 |
| FTS5 baseline | single-session-user | 30 | 1.000 | 1.000 | 0.950 | 0.967 | 0.882 | 0.917 | 0.000 |
| FTS5 baseline | temporal-reasoning | 59 | 0.763 | 0.940 | 0.699 | 0.824 | 0.681 | 0.688 | 0.000 |
| FTS5 baseline | unanswerable | 15 | - | - | - | - | - | - | 0.000 |

<details><summary>Development half</summary>

#### sessions, development half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 237 | 0.852 | 0.954 | 0.312 | 0.747 | 0.810 | 0.886 | 0.893 | 0.897 | 0.884 |
| lexical + recency | current | 237 | 0.852 | 0.954 | 0.312 | 0.751 | 0.810 | 0.882 | 0.893 | 0.897 | 0.882 |
| lexical + recency + static | current | 237 | 0.865 | 0.954 | 0.316 | 0.768 | 0.823 | 0.907 | 0.898 | 0.905 | 0.894 |
| static only | current | 237 | 0.869 | 0.979 | 0.316 | 0.806 | 0.895 | 0.954 | 0.943 | 0.915 | 0.917 |
| lexical + recency + transformer | current | 237 | 0.865 | 0.954 | 0.312 | 0.772 | 0.814 | 0.911 | 0.896 | 0.905 | 0.893 |
| transformer only | current | 237 | 0.865 | 0.966 | 0.321 | 0.789 | 0.861 | 0.937 | 0.927 | 0.912 | 0.910 |
| FTS5 baseline | fixed | 237 | 0.823 | 0.945 | 0.316 | 0.726 | 0.772 | 0.865 | 0.864 | 0.872 | 0.858 |
| lexical | untuned | 237 | 0.848 | 0.949 | 0.312 | 0.743 | 0.810 | 0.882 | 0.887 | 0.896 | 0.883 |
| lexical + recency | untuned | 237 | 0.844 | 0.954 | 0.312 | 0.738 | 0.814 | 0.882 | 0.891 | 0.895 | 0.882 |
| lexical + recency + static | untuned | 237 | 0.873 | 0.970 | 0.321 | 0.810 | 0.869 | 0.920 | 0.929 | 0.915 | 0.912 |
| static only | untuned | 237 | 0.869 | 0.979 | 0.316 | 0.806 | 0.895 | 0.954 | 0.943 | 0.915 | 0.917 |
| lexical + recency + transformer | untuned | 237 | 0.865 | 0.979 | 0.321 | 0.810 | 0.878 | 0.911 | 0.939 | 0.911 | 0.907 |
| transformer only | untuned | 237 | 0.865 | 0.966 | 0.321 | 0.789 | 0.861 | 0.937 | 0.927 | 0.913 | 0.910 |

#### turns, development half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 237 | 0.468 | 0.797 | 0.565 | 0.692 | 0.325 | 0.569 | 0.678 | 0.783 | 0.611 | 0.618 |
| lexical + recency | current | 237 | 0.468 | 0.797 | 0.565 | 0.696 | 0.325 | 0.567 | 0.678 | 0.787 | 0.611 | 0.619 |
| lexical + recency + static | current | 237 | 0.468 | 0.819 | 0.591 | 0.722 | 0.325 | 0.597 | 0.699 | 0.802 | 0.616 | 0.630 |
| static only | current | 237 | 0.481 | 0.823 | 0.565 | 0.717 | 0.309 | 0.566 | 0.685 | 0.804 | 0.621 | 0.627 |
| lexical + recency + transformer | current | 237 | 0.460 | 0.806 | 0.561 | 0.705 | 0.323 | 0.576 | 0.682 | 0.792 | 0.611 | 0.623 |
| transformer only | current | 237 | 0.283 | 0.730 | 0.426 | 0.599 | 0.208 | 0.472 | 0.564 | 0.707 | 0.479 | 0.500 |
| FTS5 baseline | fixed | 237 | 0.549 | 0.797 | 0.565 | 0.696 | 0.382 | 0.596 | 0.677 | 0.772 | 0.662 | 0.645 |
| lexical | untuned | 237 | 0.451 | 0.751 | 0.511 | 0.540 | 0.310 | 0.563 | 0.627 | 0.652 | 0.580 | 0.557 |
| lexical + recency | untuned | 237 | 0.447 | 0.751 | 0.506 | 0.540 | 0.308 | 0.563 | 0.625 | 0.652 | 0.579 | 0.557 |
| lexical + recency + static | untuned | 237 | 0.502 | 0.789 | 0.549 | 0.561 | 0.334 | 0.603 | 0.662 | 0.683 | 0.630 | 0.600 |
| static only | untuned | 237 | 0.481 | 0.785 | 0.515 | 0.544 | 0.309 | 0.563 | 0.641 | 0.673 | 0.602 | 0.575 |
| lexical + recency + transformer | untuned | 237 | 0.418 | 0.722 | 0.460 | 0.481 | 0.301 | 0.527 | 0.583 | 0.616 | 0.551 | 0.525 |
| transformer only | untuned | 237 | 0.283 | 0.629 | 0.354 | 0.376 | 0.208 | 0.440 | 0.480 | 0.512 | 0.436 | 0.415 |

#### delivered, development half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 237 | 0.806 | 0.708 | 3928 | 0.000 | 0.000 | 0.367 | 558 | 0.536 | 0.983 |
| lexical + recency | current | 237 | 0.810 | 0.713 | 3927 | 0.000 | 0.000 | 0.367 | 558 | 0.536 | 0.983 |
| lexical + recency + static | current | 237 | 0.840 | 0.733 | 3925 | 0.000 | 0.000 | 0.367 | 558 | 0.536 | 0.983 |
| static only | current | 237 | 0.865 | 0.753 | 3802 | 0.000 | 0.000 | 0.865 | 3802 | 0.000 | 0.000 |
| lexical + recency + transformer | current | 237 | 0.814 | 0.717 | 3933 | 0.000 | 0.000 | 0.367 | 558 | 0.536 | 0.983 |
| transformer only | current | 237 | 0.734 | 0.611 | 3868 | 0.000 | 0.000 | 0.734 | 3868 | 0.000 | 0.000 |
| FTS5 baseline | fixed | 237 | 0.789 | 0.676 | 3977 | 0.000 | - | - | - | - | - |
| lexical | untuned | 237 | 0.759 | 0.647 | 3878 | 0.000 | 0.000 | 0.679 | 2274 | 0.059 | 0.468 |
| lexical + recency | untuned | 237 | 0.759 | 0.647 | 3880 | 0.000 | 0.000 | 0.679 | 2274 | 0.059 | 0.468 |
| lexical + recency + static | untuned | 237 | 0.802 | 0.681 | 3837 | 0.000 | 0.000 | 0.696 | 2230 | 0.059 | 0.468 |
| static only | untuned | 237 | 0.806 | 0.670 | 3642 | 0.000 | 0.000 | 0.806 | 3642 | 0.000 | 0.000 |
| lexical + recency + transformer | untuned | 237 | 0.747 | 0.609 | 3890 | 0.000 | 0.000 | 0.671 | 2272 | 0.059 | 0.468 |
| transformer only | untuned | 237 | 0.654 | 0.507 | 3697 | 0.000 | 0.000 | 0.654 | 3697 | 0.000 | 0.000 |

#### by question type, development half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | knowledge-update | 32 | 0.969 | 1.000 | 0.844 | 0.922 | 0.748 | 0.859 | 0.000 |
| lexical | multi-session | 60 | 0.650 | 0.889 | 0.524 | 0.674 | 0.502 | 0.549 | 0.000 |
| lexical | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.969 | 0.851 | 0.906 | 0.000 |
| lexical | single-session-preference | 11 | 0.636 | 0.909 | 0.409 | 0.455 | 0.305 | 0.455 | 0.000 |
| lexical | single-session-user | 34 | 0.971 | 1.000 | 0.853 | 0.941 | 0.703 | 0.912 | 0.000 |
| lexical | temporal-reasoning | 68 | 0.735 | 0.914 | 0.599 | 0.700 | 0.557 | 0.624 | 0.000 |
| lexical | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency | knowledge-update | 32 | 0.969 | 1.000 | 0.844 | 0.922 | 0.747 | 0.859 | 0.000 |
| lexical + recency | multi-session | 60 | 0.650 | 0.876 | 0.524 | 0.674 | 0.502 | 0.549 | 0.000 |
| lexical + recency | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.969 | 0.851 | 0.906 | 0.000 |
| lexical + recency | single-session-preference | 11 | 0.636 | 0.909 | 0.409 | 0.455 | 0.305 | 0.455 | 0.000 |
| lexical + recency | single-session-user | 34 | 0.971 | 1.000 | 0.853 | 0.941 | 0.703 | 0.912 | 0.000 |
| lexical + recency | temporal-reasoning | 68 | 0.735 | 0.914 | 0.599 | 0.714 | 0.561 | 0.638 | 0.000 |
| lexical + recency | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency + static | knowledge-update | 32 | 1.000 | 1.000 | 0.844 | 0.938 | 0.753 | 0.859 | 0.000 |
| lexical + recency + static | multi-session | 60 | 0.667 | 0.911 | 0.561 | 0.715 | 0.528 | 0.580 | 0.000 |
| lexical + recency + static | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.906 | 0.831 | 0.875 | 0.000 |
| lexical + recency + static | single-session-preference | 11 | 0.636 | 0.909 | 0.409 | 0.500 | 0.330 | 0.500 | 0.000 |
| lexical + recency + static | single-session-user | 34 | 0.971 | 1.000 | 0.882 | 0.941 | 0.713 | 0.912 | 0.000 |
| lexical + recency + static | temporal-reasoning | 68 | 0.750 | 0.921 | 0.626 | 0.744 | 0.576 | 0.690 | 0.000 |
| lexical + recency + static | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| static only | knowledge-update | 32 | 1.000 | 1.000 | 0.812 | 0.922 | 0.765 | 0.859 | 0.000 |
| static only | multi-session | 60 | 0.833 | 0.975 | 0.620 | 0.781 | 0.602 | 0.732 | 0.000 |
| static only | single-session-assistant | 32 | 1.000 | 1.000 | 0.812 | 0.844 | 0.616 | 0.844 | 0.000 |
| static only | single-session-preference | 11 | 0.909 | 0.909 | 0.424 | 0.561 | 0.375 | 0.561 | 0.000 |
| static only | single-session-user | 34 | 1.000 | 1.000 | 0.824 | 0.882 | 0.717 | 0.853 | 0.000 |
| static only | temporal-reasoning | 68 | 0.794 | 0.929 | 0.594 | 0.751 | 0.586 | 0.660 | 0.000 |
| static only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency + transformer | knowledge-update | 32 | 0.969 | 1.000 | 0.828 | 0.953 | 0.740 | 0.891 | 0.000 |
| lexical + recency + transformer | multi-session | 60 | 0.650 | 0.927 | 0.521 | 0.693 | 0.509 | 0.548 | 0.000 |
| lexical + recency + transformer | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.906 | 0.831 | 0.906 | 0.000 |
| lexical + recency + transformer | single-session-preference | 11 | 0.727 | 0.909 | 0.409 | 0.455 | 0.330 | 0.409 | 0.000 |
| lexical + recency + transformer | single-session-user | 34 | 0.971 | 1.000 | 0.882 | 0.941 | 0.717 | 0.912 | 0.000 |
| lexical + recency + transformer | temporal-reasoning | 68 | 0.735 | 0.921 | 0.608 | 0.729 | 0.569 | 0.648 | 0.000 |
| lexical + recency + transformer | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| transformer only | knowledge-update | 32 | 0.969 | 1.000 | 0.609 | 0.891 | 0.567 | 0.719 | 0.000 |
| transformer only | multi-session | 60 | 0.783 | 0.969 | 0.389 | 0.580 | 0.392 | 0.426 | 0.000 |
| transformer only | single-session-assistant | 32 | 1.000 | 1.000 | 0.938 | 0.969 | 0.853 | 0.938 | 0.000 |
| transformer only | single-session-preference | 11 | 0.909 | 0.909 | 0.530 | 0.530 | 0.369 | 0.530 | 0.000 |
| transformer only | single-session-user | 34 | 0.971 | 0.971 | 0.794 | 0.882 | 0.583 | 0.853 | 0.000 |
| transformer only | temporal-reasoning | 68 | 0.750 | 0.928 | 0.412 | 0.550 | 0.378 | 0.461 | 0.000 |
| transformer only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| FTS5 baseline | knowledge-update | 32 | 0.938 | 1.000 | 0.859 | 0.938 | 0.786 | 0.859 | 0.000 |
| FTS5 baseline | multi-session | 60 | 0.567 | 0.868 | 0.483 | 0.629 | 0.498 | 0.461 | 0.000 |
| FTS5 baseline | single-session-assistant | 32 | 1.000 | 1.000 | 0.906 | 0.969 | 0.854 | 0.906 | 0.000 |
| FTS5 baseline | single-session-preference | 11 | 0.455 | 0.727 | 0.273 | 0.500 | 0.265 | 0.409 | 0.000 |
| FTS5 baseline | single-session-user | 34 | 1.000 | 1.000 | 0.882 | 0.912 | 0.811 | 0.882 | 0.000 |
| FTS5 baseline | temporal-reasoning | 68 | 0.706 | 0.886 | 0.619 | 0.702 | 0.588 | 0.611 | 0.000 |
| FTS5 baseline | unanswerable | 15 | - | - | - | - | - | - | 0.000 |

</details>

#### Differences on the test half

Mean of the paired differences with a 95% bootstrap interval.

| system | compared with | metric | difference | interval |
|---|---|---|---:|---:|
| lexical, current | FTS5 baseline | session.all@5 | +0.047 | +0.013 to +0.082 |
| lexical, current | FTS5 baseline | turn.share@10 | +0.004 | -0.027 to +0.034 |
| lexical, current | FTS5 baseline | turn.ndcg@10 | -0.008 | -0.036 to +0.020 |
| lexical, current | FTS5 baseline | ask.turn.share | +0.052 | +0.015 to +0.088 |
| lexical, current | lexical, untuned | session.all@5 | -0.009 | -0.021 to +0.000 |
| lexical, current | lexical, untuned | turn.share@10 | +0.118 | +0.079 to +0.159 |
| lexical, current | lexical, untuned | turn.ndcg@10 | +0.053 | +0.035 to +0.074 |
| lexical, current | lexical, untuned | ask.turn.share | +0.064 | +0.029 to +0.102 |
| lexical + recency, current | FTS5 baseline | session.all@5 | +0.047 | +0.013 to +0.082 |
| lexical + recency, current | FTS5 baseline | turn.share@10 | +0.006 | -0.024 to +0.036 |
| lexical + recency, current | FTS5 baseline | turn.ndcg@10 | -0.007 | -0.035 to +0.021 |
| lexical + recency, current | FTS5 baseline | ask.turn.share | +0.052 | +0.015 to +0.088 |
| lexical + recency, current | lexical + recency, untuned | session.all@5 | -0.004 | -0.013 to +0.000 |
| lexical + recency, current | lexical + recency, untuned | turn.share@10 | +0.120 | +0.081 to +0.161 |
| lexical + recency, current | lexical + recency, untuned | turn.ndcg@10 | +0.058 | +0.038 to +0.078 |
| lexical + recency, current | lexical + recency, untuned | ask.turn.share | +0.065 | +0.029 to +0.102 |
| lexical + recency + static, current | FTS5 baseline | session.all@5 | +0.056 | +0.021 to +0.090 |
| lexical + recency + static, current | FTS5 baseline | turn.share@10 | +0.025 | -0.006 to +0.056 |
| lexical + recency + static, current | FTS5 baseline | turn.ndcg@10 | +0.007 | -0.021 to +0.035 |
| lexical + recency + static, current | FTS5 baseline | ask.turn.share | +0.067 | +0.029 to +0.105 |
| lexical + recency + static, current | lexical + recency, current | session.all@5 | +0.009 | +0.000 to +0.021 |
| lexical + recency + static, current | lexical + recency, current | turn.share@10 | +0.019 | +0.004 to +0.037 |
| lexical + recency + static, current | lexical + recency, current | turn.ndcg@10 | +0.014 | +0.005 to +0.024 |
| lexical + recency + static, current | lexical + recency, current | ask.turn.share | +0.015 | +0.003 to +0.029 |
| lexical + recency + static, current | lexical + recency + static, untuned | session.all@5 | +0.004 | -0.017 to +0.026 |
| lexical + recency + static, current | lexical + recency + static, untuned | turn.share@10 | +0.142 | +0.103 to +0.183 |
| lexical + recency + static, current | lexical + recency + static, untuned | turn.ndcg@10 | +0.058 | +0.032 to +0.085 |
| lexical + recency + static, current | lexical + recency + static, untuned | ask.turn.share | +0.081 | +0.042 to +0.121 |
| static only, current | FTS5 baseline | session.all@5 | +0.082 | +0.039 to +0.124 |
| static only, current | FTS5 baseline | turn.share@10 | +0.040 | -0.001 to +0.082 |
| static only, current | FTS5 baseline | turn.ndcg@10 | -0.010 | -0.047 to +0.027 |
| static only, current | FTS5 baseline | ask.turn.share | +0.091 | +0.043 to +0.140 |
| static only, current | lexical + recency, current | session.all@5 | +0.034 | +0.000 to +0.069 |
| static only, current | lexical + recency, current | turn.share@10 | +0.035 | -0.004 to +0.073 |
| static only, current | lexical + recency, current | turn.ndcg@10 | -0.002 | -0.038 to +0.033 |
| static only, current | lexical + recency, current | ask.turn.share | +0.039 | -0.001 to +0.081 |
| static only, current | static only, untuned | session.all@5 | +0.000 | +0.000 to +0.000 |
| static only, current | static only, untuned | turn.share@10 | +0.142 | +0.098 to +0.188 |
| static only, current | static only, untuned | turn.ndcg@10 | +0.059 | +0.039 to +0.080 |
| static only, current | static only, untuned | ask.turn.share | +0.106 | +0.064 to +0.151 |
| lexical + recency + transformer, current | FTS5 baseline | session.all@5 | +0.056 | +0.021 to +0.090 |
| lexical + recency + transformer, current | FTS5 baseline | turn.share@10 | +0.021 | -0.009 to +0.052 |
| lexical + recency + transformer, current | FTS5 baseline | turn.ndcg@10 | -0.002 | -0.029 to +0.026 |
| lexical + recency + transformer, current | FTS5 baseline | ask.turn.share | +0.051 | +0.014 to +0.088 |
| lexical + recency + transformer, current | lexical + recency, current | session.all@5 | +0.009 | +0.000 to +0.021 |
| lexical + recency + transformer, current | lexical + recency, current | turn.share@10 | +0.016 | -0.001 to +0.035 |
| lexical + recency + transformer, current | lexical + recency, current | turn.ndcg@10 | +0.006 | -0.003 to +0.015 |
| lexical + recency + transformer, current | lexical + recency, current | ask.turn.share | -0.001 | -0.014 to +0.012 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | session.all@5 | -0.013 | -0.034 to +0.004 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | turn.share@10 | +0.193 | +0.149 to +0.239 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | turn.ndcg@10 | +0.119 | +0.088 to +0.151 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | ask.turn.share | +0.126 | +0.082 to +0.169 |
| transformer only, current | FTS5 baseline | session.all@5 | +0.060 | +0.017 to +0.103 |
| transformer only, current | FTS5 baseline | turn.share@10 | -0.057 | -0.112 to -0.003 |
| transformer only, current | FTS5 baseline | turn.ndcg@10 | -0.117 | -0.163 to -0.070 |
| transformer only, current | FTS5 baseline | ask.turn.share | -0.046 | -0.104 to +0.013 |
| transformer only, current | lexical + recency, current | session.all@5 | +0.013 | -0.026 to +0.047 |
| transformer only, current | lexical + recency, current | turn.share@10 | -0.062 | -0.113 to -0.011 |
| transformer only, current | lexical + recency, current | turn.ndcg@10 | -0.109 | -0.155 to -0.063 |
| transformer only, current | lexical + recency, current | ask.turn.share | -0.098 | -0.155 to -0.042 |
| transformer only, current | transformer only, untuned | session.all@5 | +0.000 | +0.000 to +0.000 |
| transformer only, current | transformer only, untuned | turn.share@10 | +0.164 | +0.124 to +0.204 |
| transformer only, current | transformer only, untuned | turn.ndcg@10 | +0.069 | +0.051 to +0.088 |
| transformer only, current | transformer only, untuned | ask.turn.share | +0.079 | +0.043 to +0.118 |

#### Time

Milliseconds per history (ingest, without computing vectors) and per question with the default limit and budget.

| arm | settings | ingest p50 | query p50 | query p95 |
|---|---|---:|---:|---:|
| lexical | current | 49.9 | 0.44 | 0.76 |
| lexical + recency | current | 49.9 | 0.42 | 0.74 |
| lexical + recency + static | current | 61.7 | 0.55 | 0.88 |
| static only | current | 61.7 | 0.11 | 0.12 |
| lexical + recency + transformer | current | 56.9 | 0.54 | 0.86 |
| transformer only | current | 56.9 | 0.10 | 0.12 |
| FTS5 baseline | fixed | 11.6 | 0.51 | 1.49 |
| lexical | untuned | 49.9 | 0.52 | 0.89 |
| lexical + recency | untuned | 49.9 | 0.50 | 0.86 |
| lexical + recency + static | untuned | 61.6 | 0.64 | 1.00 |
| static only | untuned | 61.6 | 0.10 | 0.12 |
| lexical + recency + transformer | untuned | 56.9 | 0.61 | 1.00 |
| transformer only | untuned | 56.9 | 0.10 | 0.12 |

### LoCoMo

10 histories, 272 sessions, 5882 turns; 5 evidence labels name no turn.

#### sessions, test half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.653 | 0.901 | 0.551 | 0.726 | 0.782 | 0.836 | 0.834 | 0.757 | 0.770 |
| lexical + recency | current | 762 | 0.653 | 0.900 | 0.551 | 0.726 | 0.782 | 0.834 | 0.833 | 0.757 | 0.769 |
| lexical + recency + graph | current | 762 | 0.651 | 0.918 | 0.551 | 0.728 | 0.800 | 0.853 | 0.852 | 0.761 | 0.777 |
| lexical + recency + static | current | 762 | 0.653 | 0.897 | 0.553 | 0.724 | 0.776 | 0.834 | 0.830 | 0.757 | 0.770 |
| static only | current | 762 | 0.312 | 0.626 | 0.254 | 0.392 | 0.500 | 0.650 | 0.556 | 0.453 | 0.490 |
| lexical + recency + transformer | current | 762 | 0.659 | 0.897 | 0.555 | 0.728 | 0.778 | 0.837 | 0.830 | 0.761 | 0.773 |
| transformer only | current | 762 | 0.364 | 0.675 | 0.297 | 0.450 | 0.557 | 0.705 | 0.612 | 0.508 | 0.546 |
| FTS5 baseline | fixed | 762 | 0.521 | 0.817 | 0.447 | 0.617 | 0.686 | 0.796 | 0.746 | 0.649 | 0.677 |
| lexical | untuned | 762 | 0.647 | 0.897 | 0.547 | 0.718 | 0.770 | 0.828 | 0.826 | 0.753 | 0.764 |
| lexical + recency | untuned | 762 | 0.647 | 0.895 | 0.547 | 0.721 | 0.770 | 0.825 | 0.825 | 0.753 | 0.764 |
| lexical + recency + graph | untuned | 762 | 0.645 | 0.914 | 0.543 | 0.730 | 0.789 | 0.851 | 0.845 | 0.760 | 0.775 |
| lexical + recency + static | untuned | 762 | 0.562 | 0.857 | 0.468 | 0.664 | 0.737 | 0.820 | 0.790 | 0.689 | 0.715 |
| static only | untuned | 762 | 0.312 | 0.626 | 0.254 | 0.392 | 0.500 | 0.650 | 0.556 | 0.454 | 0.490 |
| lexical + recency + transformer | untuned | 762 | 0.572 | 0.867 | 0.479 | 0.671 | 0.753 | 0.832 | 0.805 | 0.697 | 0.726 |
| transformer only | untuned | 762 | 0.364 | 0.675 | 0.297 | 0.450 | 0.557 | 0.705 | 0.612 | 0.509 | 0.546 |

#### turns, test half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.345 | 0.587 | 0.486 | 0.555 | 0.312 | 0.467 | 0.528 | 0.606 | 0.457 | 0.472 |
| lexical + recency | current | 762 | 0.345 | 0.587 | 0.486 | 0.555 | 0.312 | 0.467 | 0.528 | 0.606 | 0.457 | 0.472 |
| lexical + recency + graph | current | 762 | 0.345 | 0.588 | 0.486 | 0.553 | 0.312 | 0.467 | 0.529 | 0.604 | 0.457 | 0.472 |
| lexical + recency + static | current | 762 | 0.334 | 0.588 | 0.484 | 0.553 | 0.303 | 0.467 | 0.528 | 0.601 | 0.451 | 0.467 |
| static only | current | 762 | 0.097 | 0.218 | 0.188 | 0.228 | 0.089 | 0.154 | 0.201 | 0.247 | 0.157 | 0.165 |
| lexical + recency + transformer | current | 762 | 0.337 | 0.593 | 0.492 | 0.557 | 0.304 | 0.467 | 0.535 | 0.608 | 0.454 | 0.471 |
| transformer only | current | 762 | 0.108 | 0.261 | 0.209 | 0.272 | 0.096 | 0.173 | 0.231 | 0.299 | 0.182 | 0.193 |
| FTS5 baseline | fixed | 762 | 0.243 | 0.451 | 0.387 | 0.449 | 0.222 | 0.350 | 0.414 | 0.486 | 0.341 | 0.357 |
| lexical | untuned | 762 | 0.337 | 0.561 | 0.454 | 0.487 | 0.304 | 0.453 | 0.499 | 0.539 | 0.437 | 0.443 |
| lexical + recency | untuned | 762 | 0.337 | 0.563 | 0.457 | 0.487 | 0.304 | 0.453 | 0.501 | 0.539 | 0.436 | 0.442 |
| lexical + recency + graph | untuned | 762 | 0.328 | 0.564 | 0.457 | 0.486 | 0.294 | 0.452 | 0.502 | 0.539 | 0.432 | 0.439 |
| lexical + recency + static | untuned | 762 | 0.232 | 0.474 | 0.389 | 0.442 | 0.207 | 0.359 | 0.426 | 0.489 | 0.338 | 0.360 |
| static only | untuned | 762 | 0.097 | 0.211 | 0.179 | 0.212 | 0.089 | 0.151 | 0.193 | 0.233 | 0.149 | 0.159 |
| lexical + recency + transformer | untuned | 762 | 0.251 | 0.511 | 0.416 | 0.474 | 0.224 | 0.394 | 0.458 | 0.522 | 0.366 | 0.388 |
| transformer only | untuned | 762 | 0.108 | 0.241 | 0.189 | 0.239 | 0.096 | 0.167 | 0.211 | 0.267 | 0.171 | 0.180 |

#### delivered, test half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.670 | 0.606 | 1426 | 0.009 | 0.121 | 0.186 | 106 | 0.694 | 1.000 |
| lexical + recency | current | 762 | 0.670 | 0.606 | 1425 | 0.009 | 0.121 | 0.186 | 106 | 0.694 | 1.000 |
| lexical + recency + graph | current | 762 | 0.668 | 0.604 | 1437 | 0.007 | 0.121 | 0.186 | 150 | 0.549 | 1.000 |
| lexical + recency + static | current | 762 | 0.664 | 0.601 | 1420 | 0.009 | 0.121 | 0.186 | 106 | 0.694 | 1.000 |
| static only | current | 762 | 0.274 | 0.247 | 1012 | 0.000 | 0.000 | 0.274 | 1012 | 0.000 | 0.000 |
| lexical + recency + transformer | current | 762 | 0.674 | 0.608 | 1432 | 0.009 | 0.121 | 0.186 | 106 | 0.694 | 1.000 |
| transformer only | current | 762 | 0.334 | 0.299 | 1487 | 0.000 | 0.000 | 0.334 | 1487 | 0.000 | 0.000 |
| FTS5 baseline | fixed | 762 | 0.538 | 0.486 | 1389 | 0.000 | - | - | - | - | - |
| lexical | untuned | 762 | 0.603 | 0.539 | 1352 | 0.012 | 0.136 | 0.397 | 329 | 0.349 | 0.949 |
| lexical + recency | untuned | 762 | 0.603 | 0.539 | 1352 | 0.012 | 0.136 | 0.397 | 329 | 0.349 | 0.949 |
| lexical + recency + graph | untuned | 762 | 0.603 | 0.539 | 1382 | 0.005 | 0.136 | 0.397 | 372 | 0.245 | 0.949 |
| lexical + recency + static | untuned | 762 | 0.550 | 0.489 | 1443 | 0.012 | 0.136 | 0.388 | 335 | 0.349 | 0.949 |
| static only | untuned | 762 | 0.261 | 0.233 | 1008 | 0.000 | 0.000 | 0.261 | 1008 | 0.000 | 0.000 |
| lexical + recency + transformer | untuned | 762 | 0.584 | 0.522 | 1464 | 0.012 | 0.136 | 0.399 | 333 | 0.349 | 0.949 |
| transformer only | untuned | 762 | 0.301 | 0.267 | 1479 | 0.000 | 0.000 | 0.301 | 1479 | 0.000 | 0.000 |

#### by question type, test half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | adversarial | 215 | 0.949 | 0.981 | 0.626 | 0.716 | 0.547 | 0.716 | 0.000 |
| lexical | multi-hop | 127 | 0.307 | 0.682 | 0.258 | 0.344 | 0.278 | 0.344 | 0.008 |
| lexical | open-domain | 48 | 0.447 | 0.606 | 0.227 | 0.260 | 0.192 | 0.260 | 0.062 |
| lexical | single-hop | 418 | 0.957 | 0.981 | 0.607 | 0.700 | 0.537 | 0.700 | 0.002 |
| lexical | temporal | 169 | 0.798 | 0.872 | 0.623 | 0.665 | 0.536 | 0.665 | 0.012 |
| lexical + recency | adversarial | 215 | 0.949 | 0.981 | 0.626 | 0.712 | 0.546 | 0.712 | 0.000 |
| lexical + recency | multi-hop | 127 | 0.307 | 0.676 | 0.258 | 0.344 | 0.278 | 0.344 | 0.008 |
| lexical + recency | open-domain | 48 | 0.447 | 0.606 | 0.227 | 0.260 | 0.192 | 0.260 | 0.062 |
| lexical + recency | single-hop | 418 | 0.955 | 0.981 | 0.607 | 0.700 | 0.537 | 0.700 | 0.002 |
| lexical + recency | temporal | 169 | 0.804 | 0.872 | 0.623 | 0.665 | 0.536 | 0.665 | 0.012 |
| lexical + recency + graph | adversarial | 215 | 0.949 | 0.977 | 0.626 | 0.702 | 0.541 | 0.702 | 0.000 |
| lexical + recency + graph | multi-hop | 127 | 0.315 | 0.692 | 0.258 | 0.344 | 0.278 | 0.344 | 0.008 |
| lexical + recency + graph | open-domain | 48 | 0.511 | 0.659 | 0.227 | 0.260 | 0.191 | 0.260 | 0.062 |
| lexical + recency + graph | single-hop | 418 | 0.969 | 0.990 | 0.607 | 0.695 | 0.536 | 0.695 | 0.000 |
| lexical + recency + graph | temporal | 169 | 0.827 | 0.902 | 0.625 | 0.669 | 0.538 | 0.669 | 0.006 |
| lexical + recency + static | adversarial | 215 | 0.949 | 0.981 | 0.640 | 0.716 | 0.545 | 0.716 | 0.000 |
| lexical + recency + static | multi-hop | 127 | 0.291 | 0.684 | 0.260 | 0.334 | 0.268 | 0.334 | 0.008 |
| lexical + recency + static | open-domain | 48 | 0.447 | 0.606 | 0.227 | 0.259 | 0.190 | 0.259 | 0.062 |
| lexical + recency + static | single-hop | 418 | 0.950 | 0.978 | 0.604 | 0.695 | 0.532 | 0.695 | 0.002 |
| lexical + recency + static | temporal | 169 | 0.804 | 0.872 | 0.625 | 0.665 | 0.531 | 0.665 | 0.012 |
| static only | adversarial | 215 | 0.647 | 0.805 | 0.263 | 0.381 | 0.238 | 0.381 | 0.000 |
| static only | multi-hop | 127 | 0.094 | 0.543 | 0.046 | 0.090 | 0.056 | 0.090 | 0.000 |
| static only | open-domain | 48 | 0.234 | 0.492 | 0.115 | 0.117 | 0.065 | 0.117 | 0.000 |
| static only | single-hop | 418 | 0.651 | 0.787 | 0.248 | 0.299 | 0.204 | 0.299 | 0.000 |
| static only | temporal | 169 | 0.506 | 0.744 | 0.226 | 0.273 | 0.178 | 0.273 | 0.000 |
| lexical + recency + transformer | adversarial | 215 | 0.958 | 0.981 | 0.644 | 0.730 | 0.558 | 0.730 | 0.000 |
| lexical + recency + transformer | multi-hop | 127 | 0.291 | 0.696 | 0.260 | 0.341 | 0.272 | 0.341 | 0.008 |
| lexical + recency + transformer | open-domain | 48 | 0.447 | 0.606 | 0.227 | 0.270 | 0.194 | 0.270 | 0.062 |
| lexical + recency + transformer | single-hop | 418 | 0.952 | 0.978 | 0.614 | 0.705 | 0.536 | 0.705 | 0.002 |
| lexical + recency + transformer | temporal | 169 | 0.804 | 0.872 | 0.631 | 0.665 | 0.536 | 0.665 | 0.012 |
| transformer only | adversarial | 215 | 0.712 | 0.837 | 0.349 | 0.421 | 0.308 | 0.421 | 0.000 |
| transformer only | multi-hop | 127 | 0.134 | 0.602 | 0.077 | 0.112 | 0.074 | 0.112 | 0.000 |
| transformer only | open-domain | 48 | 0.277 | 0.470 | 0.120 | 0.125 | 0.106 | 0.125 | 0.000 |
| transformer only | single-hop | 418 | 0.713 | 0.840 | 0.285 | 0.357 | 0.234 | 0.357 | 0.000 |
| transformer only | temporal | 169 | 0.565 | 0.779 | 0.243 | 0.346 | 0.207 | 0.346 | 0.000 |
| FTS5 baseline | adversarial | 215 | 0.888 | 0.949 | 0.535 | 0.633 | 0.459 | 0.633 | 0.000 |
| FTS5 baseline | multi-hop | 127 | 0.173 | 0.629 | 0.110 | 0.179 | 0.126 | 0.179 | 0.000 |
| FTS5 baseline | open-domain | 48 | 0.319 | 0.627 | 0.131 | 0.164 | 0.126 | 0.164 | 0.000 |
| FTS5 baseline | single-hop | 418 | 0.868 | 0.938 | 0.521 | 0.603 | 0.442 | 0.603 | 0.000 |
| FTS5 baseline | temporal | 169 | 0.720 | 0.876 | 0.458 | 0.516 | 0.383 | 0.516 | 0.000 |

<details><summary>Development half</summary>

#### sessions, development half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.661 | 0.895 | 0.547 | 0.724 | 0.766 | 0.853 | 0.830 | 0.764 | 0.779 |
| lexical + recency | current | 778 | 0.657 | 0.895 | 0.545 | 0.724 | 0.766 | 0.849 | 0.830 | 0.761 | 0.777 |
| lexical + recency + graph | current | 778 | 0.666 | 0.911 | 0.552 | 0.734 | 0.779 | 0.867 | 0.844 | 0.773 | 0.790 |
| lexical + recency + static | current | 778 | 0.663 | 0.897 | 0.546 | 0.726 | 0.768 | 0.853 | 0.830 | 0.766 | 0.780 |
| static only | current | 778 | 0.329 | 0.635 | 0.267 | 0.417 | 0.525 | 0.689 | 0.572 | 0.470 | 0.513 |
| lexical + recency + transformer | current | 778 | 0.667 | 0.895 | 0.551 | 0.726 | 0.769 | 0.853 | 0.830 | 0.768 | 0.782 |
| transformer only | current | 778 | 0.385 | 0.726 | 0.319 | 0.511 | 0.600 | 0.721 | 0.657 | 0.537 | 0.576 |
| FTS5 baseline | fixed | 778 | 0.551 | 0.835 | 0.459 | 0.617 | 0.711 | 0.803 | 0.766 | 0.675 | 0.696 |
| lexical | untuned | 778 | 0.655 | 0.885 | 0.541 | 0.719 | 0.763 | 0.834 | 0.823 | 0.755 | 0.767 |
| lexical + recency | untuned | 778 | 0.655 | 0.885 | 0.541 | 0.717 | 0.763 | 0.832 | 0.823 | 0.755 | 0.767 |
| lexical + recency + graph | untuned | 778 | 0.658 | 0.901 | 0.542 | 0.723 | 0.775 | 0.854 | 0.837 | 0.762 | 0.777 |
| lexical + recency + static | untuned | 778 | 0.573 | 0.872 | 0.468 | 0.675 | 0.748 | 0.832 | 0.807 | 0.700 | 0.725 |
| static only | untuned | 778 | 0.329 | 0.635 | 0.267 | 0.417 | 0.525 | 0.689 | 0.572 | 0.470 | 0.513 |
| lexical + recency + transformer | untuned | 778 | 0.577 | 0.899 | 0.475 | 0.694 | 0.765 | 0.835 | 0.831 | 0.712 | 0.737 |
| transformer only | untuned | 778 | 0.385 | 0.726 | 0.319 | 0.511 | 0.600 | 0.721 | 0.657 | 0.538 | 0.576 |

#### turns, development half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.348 | 0.590 | 0.483 | 0.554 | 0.309 | 0.469 | 0.530 | 0.615 | 0.459 | 0.474 |
| lexical + recency | current | 778 | 0.348 | 0.591 | 0.483 | 0.552 | 0.309 | 0.472 | 0.531 | 0.614 | 0.459 | 0.474 |
| lexical + recency + graph | current | 778 | 0.351 | 0.590 | 0.481 | 0.550 | 0.312 | 0.472 | 0.529 | 0.611 | 0.460 | 0.474 |
| lexical + recency + static | current | 778 | 0.341 | 0.592 | 0.484 | 0.552 | 0.301 | 0.472 | 0.532 | 0.613 | 0.456 | 0.471 |
| static only | current | 778 | 0.099 | 0.241 | 0.197 | 0.246 | 0.091 | 0.168 | 0.217 | 0.271 | 0.165 | 0.177 |
| lexical + recency + transformer | current | 778 | 0.342 | 0.595 | 0.486 | 0.556 | 0.301 | 0.469 | 0.534 | 0.617 | 0.456 | 0.472 |
| transformer only | current | 778 | 0.112 | 0.266 | 0.214 | 0.268 | 0.100 | 0.204 | 0.236 | 0.298 | 0.191 | 0.200 |
| FTS5 baseline | fixed | 778 | 0.239 | 0.461 | 0.377 | 0.445 | 0.213 | 0.356 | 0.412 | 0.492 | 0.344 | 0.357 |
| lexical | untuned | 778 | 0.339 | 0.547 | 0.434 | 0.470 | 0.301 | 0.442 | 0.485 | 0.532 | 0.430 | 0.434 |
| lexical + recency | untuned | 778 | 0.341 | 0.547 | 0.434 | 0.468 | 0.302 | 0.445 | 0.485 | 0.531 | 0.430 | 0.434 |
| lexical + recency + graph | untuned | 778 | 0.341 | 0.547 | 0.434 | 0.470 | 0.302 | 0.446 | 0.485 | 0.532 | 0.430 | 0.434 |
| lexical + recency + static | untuned | 778 | 0.245 | 0.508 | 0.401 | 0.459 | 0.217 | 0.377 | 0.450 | 0.517 | 0.357 | 0.377 |
| static only | untuned | 778 | 0.099 | 0.227 | 0.185 | 0.223 | 0.091 | 0.166 | 0.203 | 0.248 | 0.157 | 0.168 |
| lexical + recency + transformer | untuned | 778 | 0.255 | 0.532 | 0.423 | 0.475 | 0.223 | 0.415 | 0.474 | 0.531 | 0.372 | 0.394 |
| transformer only | untuned | 778 | 0.112 | 0.253 | 0.203 | 0.234 | 0.100 | 0.196 | 0.224 | 0.260 | 0.180 | 0.185 |

#### delivered, development half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.685 | 0.615 | 1404 | 0.006 | 0.111 | 0.225 | 122 | 0.657 | 1.000 |
| lexical + recency | current | 778 | 0.685 | 0.614 | 1404 | 0.006 | 0.111 | 0.225 | 122 | 0.657 | 1.000 |
| lexical + recency + graph | current | 778 | 0.681 | 0.611 | 1415 | 0.001 | 0.111 | 0.227 | 156 | 0.536 | 1.000 |
| lexical + recency + static | current | 778 | 0.681 | 0.613 | 1404 | 0.006 | 0.111 | 0.225 | 122 | 0.657 | 1.000 |
| static only | current | 778 | 0.303 | 0.271 | 982 | 0.000 | 0.000 | 0.303 | 982 | 0.000 | 0.000 |
| lexical + recency + transformer | current | 778 | 0.686 | 0.617 | 1412 | 0.006 | 0.111 | 0.225 | 122 | 0.657 | 1.000 |
| transformer only | current | 778 | 0.335 | 0.298 | 1458 | 0.000 | 0.000 | 0.335 | 1458 | 0.000 | 0.000 |
| FTS5 baseline | fixed | 778 | 0.546 | 0.492 | 1369 | 0.000 | - | - | - | - | - |
| lexical | untuned | 778 | 0.604 | 0.532 | 1315 | 0.008 | 0.147 | 0.392 | 314 | 0.343 | 0.958 |
| lexical + recency | untuned | 778 | 0.603 | 0.531 | 1315 | 0.008 | 0.147 | 0.392 | 314 | 0.343 | 0.958 |
| lexical + recency + graph | untuned | 778 | 0.604 | 0.532 | 1344 | 0.003 | 0.147 | 0.394 | 347 | 0.260 | 0.958 |
| lexical + recency + static | untuned | 778 | 0.588 | 0.517 | 1392 | 0.008 | 0.147 | 0.392 | 317 | 0.343 | 0.958 |
| static only | untuned | 778 | 0.283 | 0.248 | 976 | 0.000 | 0.000 | 0.283 | 976 | 0.000 | 0.000 |
| lexical + recency + transformer | untuned | 778 | 0.601 | 0.531 | 1409 | 0.008 | 0.147 | 0.394 | 317 | 0.343 | 0.958 |
| transformer only | untuned | 778 | 0.295 | 0.260 | 1453 | 0.000 | 0.000 | 0.295 | 1453 | 0.000 | 0.000 |

#### by question type, development half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | adversarial | 231 | 0.974 | 0.983 | 0.628 | 0.723 | 0.536 | 0.723 | 0.000 |
| lexical | multi-hop | 155 | 0.316 | 0.770 | 0.221 | 0.348 | 0.262 | 0.348 | 0.006 |
| lexical | open-domain | 48 | 0.444 | 0.611 | 0.294 | 0.370 | 0.259 | 0.370 | 0.021 |
| lexical | single-hop | 423 | 0.931 | 0.969 | 0.612 | 0.688 | 0.525 | 0.688 | 0.005 |
| lexical | temporal | 152 | 0.862 | 0.918 | 0.689 | 0.753 | 0.610 | 0.753 | 0.007 |
| lexical + recency | adversarial | 231 | 0.970 | 0.983 | 0.628 | 0.723 | 0.536 | 0.723 | 0.000 |
| lexical + recency | multi-hop | 155 | 0.316 | 0.764 | 0.224 | 0.347 | 0.261 | 0.347 | 0.006 |
| lexical + recency | open-domain | 48 | 0.444 | 0.611 | 0.294 | 0.359 | 0.256 | 0.359 | 0.021 |
| lexical + recency | single-hop | 423 | 0.931 | 0.969 | 0.612 | 0.688 | 0.526 | 0.688 | 0.005 |
| lexical + recency | temporal | 152 | 0.862 | 0.911 | 0.689 | 0.753 | 0.610 | 0.753 | 0.007 |
| lexical + recency + graph | adversarial | 231 | 0.970 | 0.983 | 0.628 | 0.723 | 0.536 | 0.723 | 0.000 |
| lexical + recency + graph | multi-hop | 155 | 0.316 | 0.771 | 0.224 | 0.345 | 0.260 | 0.345 | 0.000 |
| lexical + recency + graph | open-domain | 48 | 0.444 | 0.611 | 0.294 | 0.359 | 0.256 | 0.359 | 0.021 |
| lexical + recency + graph | single-hop | 423 | 0.948 | 0.986 | 0.609 | 0.686 | 0.527 | 0.686 | 0.000 |
| lexical + recency + graph | temporal | 152 | 0.882 | 0.951 | 0.689 | 0.747 | 0.608 | 0.747 | 0.000 |
| lexical + recency + static | adversarial | 231 | 0.970 | 0.987 | 0.641 | 0.719 | 0.533 | 0.719 | 0.000 |
| lexical + recency + static | multi-hop | 155 | 0.316 | 0.767 | 0.222 | 0.345 | 0.258 | 0.345 | 0.006 |
| lexical + recency + static | open-domain | 48 | 0.444 | 0.619 | 0.294 | 0.370 | 0.268 | 0.370 | 0.021 |
| lexical + recency + static | single-hop | 423 | 0.934 | 0.972 | 0.614 | 0.686 | 0.523 | 0.686 | 0.005 |
| lexical + recency + static | temporal | 152 | 0.862 | 0.911 | 0.689 | 0.753 | 0.603 | 0.753 | 0.007 |
| static only | adversarial | 231 | 0.632 | 0.788 | 0.286 | 0.411 | 0.261 | 0.411 | 0.000 |
| static only | multi-hop | 155 | 0.090 | 0.511 | 0.049 | 0.076 | 0.054 | 0.076 | 0.000 |
| static only | open-domain | 48 | 0.289 | 0.663 | 0.080 | 0.169 | 0.100 | 0.169 | 0.000 |
| static only | single-hop | 423 | 0.674 | 0.837 | 0.273 | 0.329 | 0.210 | 0.329 | 0.000 |
| static only | temporal | 152 | 0.625 | 0.807 | 0.271 | 0.338 | 0.230 | 0.338 | 0.000 |
| lexical + recency + transformer | adversarial | 231 | 0.970 | 0.983 | 0.652 | 0.723 | 0.537 | 0.723 | 0.000 |
| lexical + recency + transformer | multi-hop | 155 | 0.323 | 0.764 | 0.225 | 0.342 | 0.258 | 0.342 | 0.006 |
| lexical + recency + transformer | open-domain | 48 | 0.444 | 0.619 | 0.306 | 0.370 | 0.260 | 0.370 | 0.021 |
| lexical + recency + transformer | single-hop | 423 | 0.936 | 0.972 | 0.619 | 0.693 | 0.525 | 0.693 | 0.005 |
| lexical + recency + transformer | temporal | 152 | 0.855 | 0.911 | 0.682 | 0.758 | 0.602 | 0.758 | 0.007 |
| transformer only | adversarial | 231 | 0.697 | 0.823 | 0.355 | 0.424 | 0.289 | 0.424 | 0.000 |
| transformer only | multi-hop | 155 | 0.194 | 0.652 | 0.064 | 0.090 | 0.067 | 0.090 | 0.000 |
| transformer only | open-domain | 48 | 0.489 | 0.711 | 0.174 | 0.185 | 0.128 | 0.185 | 0.000 |
| transformer only | single-hop | 423 | 0.726 | 0.844 | 0.267 | 0.347 | 0.231 | 0.347 | 0.000 |
| transformer only | temporal | 152 | 0.697 | 0.821 | 0.346 | 0.407 | 0.272 | 0.407 | 0.000 |
| FTS5 baseline | adversarial | 231 | 0.892 | 0.939 | 0.519 | 0.602 | 0.427 | 0.602 | 0.000 |
| FTS5 baseline | multi-hop | 155 | 0.206 | 0.641 | 0.123 | 0.193 | 0.142 | 0.193 | 0.000 |
| FTS5 baseline | open-domain | 48 | 0.422 | 0.694 | 0.198 | 0.302 | 0.176 | 0.302 | 0.000 |
| FTS5 baseline | single-hop | 423 | 0.901 | 0.953 | 0.497 | 0.567 | 0.423 | 0.567 | 0.000 |
| FTS5 baseline | temporal | 152 | 0.783 | 0.897 | 0.534 | 0.644 | 0.449 | 0.644 | 0.000 |

</details>

#### Differences on the test half

Mean of the paired differences with a 95% bootstrap interval.

| system | compared with | metric | difference | interval |
|---|---|---|---:|---:|
| lexical, current | FTS5 baseline | session.all@5 | +0.096 | +0.070 to +0.122 |
| lexical, current | FTS5 baseline | turn.share@10 | +0.120 | +0.094 to +0.145 |
| lexical, current | FTS5 baseline | turn.ndcg@10 | +0.115 | +0.097 to +0.134 |
| lexical, current | FTS5 baseline | ask.turn.share | +0.120 | +0.094 to +0.145 |
| lexical, current | lexical, untuned | session.all@5 | +0.012 | +0.003 to +0.021 |
| lexical, current | lexical, untuned | turn.share@10 | +0.067 | +0.048 to +0.086 |
| lexical, current | lexical, untuned | turn.ndcg@10 | +0.030 | +0.022 to +0.038 |
| lexical, current | lexical, untuned | ask.turn.share | +0.067 | +0.048 to +0.086 |
| lexical + recency, current | FTS5 baseline | session.all@5 | +0.096 | +0.070 to +0.122 |
| lexical + recency, current | FTS5 baseline | turn.share@10 | +0.120 | +0.094 to +0.145 |
| lexical + recency, current | FTS5 baseline | turn.ndcg@10 | +0.115 | +0.097 to +0.134 |
| lexical + recency, current | FTS5 baseline | ask.turn.share | +0.120 | +0.094 to +0.145 |
| lexical + recency, current | lexical + recency, untuned | session.all@5 | +0.012 | +0.003 to +0.021 |
| lexical + recency, current | lexical + recency, untuned | turn.share@10 | +0.067 | +0.048 to +0.086 |
| lexical + recency, current | lexical + recency, untuned | turn.ndcg@10 | +0.030 | +0.022 to +0.038 |
| lexical + recency, current | lexical + recency, untuned | ask.turn.share | +0.067 | +0.048 to +0.086 |
| lexical + recency + graph, current | FTS5 baseline | session.all@5 | +0.114 | +0.088 to +0.141 |
| lexical + recency + graph, current | FTS5 baseline | turn.share@10 | +0.118 | +0.092 to +0.143 |
| lexical + recency + graph, current | FTS5 baseline | turn.ndcg@10 | +0.115 | +0.096 to +0.134 |
| lexical + recency + graph, current | FTS5 baseline | ask.turn.share | +0.118 | +0.092 to +0.143 |
| lexical + recency + graph, current | lexical + recency, current | session.all@5 | +0.018 | +0.009 to +0.029 |
| lexical + recency + graph, current | lexical + recency, current | turn.share@10 | -0.002 | -0.007 to +0.002 |
| lexical + recency + graph, current | lexical + recency, current | turn.ndcg@10 | -0.001 | -0.002 to +0.001 |
| lexical + recency + graph, current | lexical + recency, current | ask.turn.share | -0.002 | -0.007 to +0.002 |
| lexical + recency + graph, current | lexical + recency + graph, untuned | session.all@5 | +0.011 | +0.000 to +0.021 |
| lexical + recency + graph, current | lexical + recency + graph, untuned | turn.share@10 | +0.065 | +0.046 to +0.085 |
| lexical + recency + graph, current | lexical + recency + graph, untuned | turn.ndcg@10 | +0.033 | +0.025 to +0.041 |
| lexical + recency + graph, current | lexical + recency + graph, untuned | ask.turn.share | +0.065 | +0.046 to +0.085 |
| lexical + recency + static, current | FTS5 baseline | session.all@5 | +0.091 | +0.064 to +0.117 |
| lexical + recency + static, current | FTS5 baseline | turn.share@10 | +0.115 | +0.090 to +0.141 |
| lexical + recency + static, current | FTS5 baseline | turn.ndcg@10 | +0.110 | +0.091 to +0.129 |
| lexical + recency + static, current | FTS5 baseline | ask.turn.share | +0.115 | +0.090 to +0.141 |
| lexical + recency + static, current | lexical + recency, current | session.all@5 | -0.005 | -0.012 to +0.000 |
| lexical + recency + static, current | lexical + recency, current | turn.share@10 | -0.004 | -0.009 to -0.001 |
| lexical + recency + static, current | lexical + recency, current | turn.ndcg@10 | -0.006 | -0.010 to -0.002 |
| lexical + recency + static, current | lexical + recency, current | ask.turn.share | -0.004 | -0.009 to -0.001 |
| lexical + recency + static, current | lexical + recency + static, untuned | session.all@5 | +0.039 | +0.021 to +0.058 |
| lexical + recency + static, current | lexical + recency + static, untuned | turn.share@10 | +0.112 | +0.088 to +0.137 |
| lexical + recency + static, current | lexical + recency + static, untuned | turn.ndcg@10 | +0.107 | +0.089 to +0.124 |
| lexical + recency + static, current | lexical + recency + static, untuned | ask.turn.share | +0.112 | +0.088 to +0.137 |
| static only, current | FTS5 baseline | session.all@5 | -0.186 | -0.220 to -0.150 |
| static only, current | FTS5 baseline | turn.share@10 | -0.239 | -0.273 to -0.207 |
| static only, current | FTS5 baseline | turn.ndcg@10 | -0.192 | -0.217 to -0.167 |
| static only, current | FTS5 baseline | ask.turn.share | -0.239 | -0.273 to -0.207 |
| static only, current | lexical + recency, current | session.all@5 | -0.282 | -0.317 to -0.246 |
| static only, current | lexical + recency, current | turn.share@10 | -0.358 | -0.393 to -0.324 |
| static only, current | lexical + recency, current | turn.ndcg@10 | -0.308 | -0.335 to -0.281 |
| static only, current | lexical + recency, current | ask.turn.share | -0.358 | -0.393 to -0.324 |
| static only, current | static only, untuned | session.all@5 | +0.000 | +0.000 to +0.000 |
| static only, current | static only, untuned | turn.share@10 | +0.015 | +0.006 to +0.024 |
| static only, current | static only, untuned | turn.ndcg@10 | +0.006 | +0.002 to +0.009 |
| static only, current | static only, untuned | ask.turn.share | +0.015 | +0.006 to +0.024 |
| lexical + recency + transformer, current | FTS5 baseline | session.all@5 | +0.092 | +0.067 to +0.118 |
| lexical + recency + transformer, current | FTS5 baseline | turn.share@10 | +0.122 | +0.097 to +0.148 |
| lexical + recency + transformer, current | FTS5 baseline | turn.ndcg@10 | +0.114 | +0.095 to +0.133 |
| lexical + recency + transformer, current | FTS5 baseline | ask.turn.share | +0.122 | +0.097 to +0.148 |
| lexical + recency + transformer, current | lexical + recency, current | session.all@5 | -0.004 | -0.013 to +0.004 |
| lexical + recency + transformer, current | lexical + recency, current | turn.share@10 | +0.003 | -0.003 to +0.009 |
| lexical + recency + transformer, current | lexical + recency, current | turn.ndcg@10 | -0.002 | -0.006 to +0.003 |
| lexical + recency + transformer, current | lexical + recency, current | ask.turn.share | +0.003 | -0.003 to +0.009 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | session.all@5 | +0.025 | +0.008 to +0.043 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | turn.share@10 | +0.086 | +0.063 to +0.109 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | turn.ndcg@10 | +0.083 | +0.065 to +0.101 |
| lexical + recency + transformer, current | lexical + recency + transformer, untuned | ask.turn.share | +0.086 | +0.063 to +0.109 |
| transformer only, current | FTS5 baseline | session.all@5 | -0.129 | -0.164 to -0.093 |
| transformer only, current | FTS5 baseline | turn.share@10 | -0.187 | -0.222 to -0.151 |
| transformer only, current | FTS5 baseline | turn.ndcg@10 | -0.163 | -0.191 to -0.136 |
| transformer only, current | FTS5 baseline | ask.turn.share | -0.187 | -0.222 to -0.151 |
| transformer only, current | lexical + recency, current | session.all@5 | -0.225 | -0.259 to -0.191 |
| transformer only, current | lexical + recency, current | turn.share@10 | -0.306 | -0.340 to -0.271 |
| transformer only, current | lexical + recency, current | turn.ndcg@10 | -0.279 | -0.306 to -0.251 |
| transformer only, current | lexical + recency, current | ask.turn.share | -0.306 | -0.340 to -0.271 |
| transformer only, current | transformer only, untuned | session.all@5 | +0.000 | +0.000 to +0.000 |
| transformer only, current | transformer only, untuned | turn.share@10 | +0.033 | +0.021 to +0.046 |
| transformer only, current | transformer only, untuned | turn.ndcg@10 | +0.013 | +0.008 to +0.018 |
| transformer only, current | transformer only, untuned | ask.turn.share | +0.033 | +0.021 to +0.046 |

#### Time

Milliseconds per history (ingest, without computing vectors) and per question with the default limit and budget.

| arm | settings | ingest p50 | query p50 | query p95 |
|---|---|---:|---:|---:|
| lexical | current | 16.5 | 0.23 | 0.39 |
| lexical + recency | current | 16.5 | 0.23 | 0.39 |
| lexical + recency + graph | current | 23.1 | 0.29 | 0.46 |
| lexical + recency + static | current | 23.5 | 0.31 | 0.47 |
| static only | current | 23.5 | 0.10 | 0.11 |
| lexical + recency + transformer | current | 19.0 | 0.31 | 0.47 |
| transformer only | current | 19.0 | 0.10 | 0.11 |
| FTS5 baseline | fixed | 4.1 | 0.33 | 0.59 |
| lexical | untuned | 16.6 | 0.26 | 0.46 |
| lexical + recency | untuned | 16.6 | 0.26 | 0.46 |
| lexical + recency + graph | untuned | 23.2 | 0.32 | 0.53 |
| lexical + recency + static | untuned | 23.2 | 0.35 | 0.54 |
| static only | untuned | 23.2 | 0.10 | 0.11 |
| lexical + recency + transformer | untuned | 19.0 | 0.35 | 0.54 |
| transformer only | untuned | 19.0 | 0.10 | 0.11 |

### Tuning, development half

- Commit: `d542534a1f`, sources `ad2776928f5d9fb3`
- Date: 2026-12-24
- Machine: Apple M5 Ultra, 30 cores, 96 GiB, macOS 27.2.1
- Compiler: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)

| stage | constant | value taken | LongMemEval | LoCoMo | mean before | mean after |
|---|---|---:|---:|---:|---:|---:|
| Delivery | per_source | 8 | 0.7159 | 0.6134 | - | 0.6646 |
| Ranking | min_prefix_chars | 6 | 0.6136 | 0.4679 | - | 0.5407 |
| Ranking | saturation | 0.9 | 0.6194 | 0.4739 | 0.5407 | 0.5467 |
| Fusion | weights.dense with rrf.k 5 | 0.25 | 0.6242 | 0.4734 | - | 0.5488 |

<details><summary>Every value that was tried</summary>

| stage | pass | constant | value | LongMemEval | LoCoMo | mean | fixture | mixed fixture | taken |
|---|---:|---|---:|---:|---:|---:|---:|---:|---|
| Delivery | 1 | per_source | 1 | 0.4803 | 0.4186 | 0.4495 | 0.8375 | 1.0000 |  |
| Delivery | 1 | per_source | 2 | 0.6515 | 0.5350 | 0.5932 | 0.9000 | 1.0000 |  |
| Delivery | 1 | per_source | 3 | 0.6987 | 0.5895 | 0.6441 | 0.9000 | 1.0000 |  |
| Delivery | 1 | per_source | 4 | 0.7078 | 0.6041 | 0.6560 | 0.9000 | 1.0000 |  |
| Delivery | 1 | per_source | 6 | 0.7131 | 0.6121 | 0.6626 | 0.9000 | 1.0000 |  |
| Delivery | 1 | per_source | 8 | 0.7159 | 0.6134 | 0.6646 | 0.9000 | 1.0000 | yes |
| Delivery | 2 | per_source | 1 | 0.4803 | 0.4186 | 0.4495 | 0.8375 | 1.0000 |  |
| Delivery | 2 | per_source | 2 | 0.6515 | 0.5350 | 0.5932 | 0.9000 | 1.0000 |  |
| Delivery | 2 | per_source | 3 | 0.6987 | 0.5895 | 0.6441 | 0.9000 | 1.0000 |  |
| Delivery | 2 | per_source | 4 | 0.7078 | 0.6041 | 0.6560 | 0.9000 | 1.0000 |  |
| Delivery | 2 | per_source | 6 | 0.7131 | 0.6121 | 0.6626 | 0.9000 | 1.0000 |  |
| Delivery | 2 | per_source | 8 | 0.7159 | 0.6134 | 0.6646 | 0.9000 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0 | 0.5117 | 0.5060 | 0.5089 | 0.9125 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.1 | 0.5278 | 0.4980 | 0.5129 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.2 | 0.5400 | 0.4975 | 0.5188 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.3 | 0.5532 | 0.4915 | 0.5224 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.4 | 0.5711 | 0.4882 | 0.5296 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.5 | 0.5812 | 0.4828 | 0.5320 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.6 | 0.5965 | 0.4748 | 0.5357 | 0.9250 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.75 | 0.6107 | 0.4659 | 0.5383 | 0.9000 | 1.0000 |  |
| Ranking | 1 | length_penalty | 0.9 | 0.6228 | 0.4552 | 0.5390 | 0.9000 | 1.0000 |  |
| Ranking | 1 | saturation | 0.4 | 0.6050 | 0.4876 | 0.5463 | 0.9250 | 1.0000 |  |
| Ranking | 1 | saturation | 0.6 | 0.6035 | 0.4790 | 0.5413 | 0.9250 | 1.0000 |  |
| Ranking | 1 | saturation | 0.9 | 0.6076 | 0.4716 | 0.5396 | 0.9250 | 1.0000 |  |
| Ranking | 1 | saturation | 1.2 | 0.6107 | 0.4659 | 0.5383 | 0.9000 | 1.0000 |  |
| Ranking | 1 | saturation | 1.5 | 0.6105 | 0.4603 | 0.5354 | 0.9000 | 1.0000 |  |
| Ranking | 1 | saturation | 2 | 0.6094 | 0.4539 | 0.5317 | 0.9000 | 1.0000 |  |
| Ranking | 1 | saturation | 3 | 0.6031 | 0.4417 | 0.5224 | 0.9000 | 1.0000 |  |
| Ranking | 1 | common_term_share | 0.05 | 0.6009 | 0.4501 | 0.5255 | 0.8750 | 1.0000 |  |
| Ranking | 1 | common_term_share | 0.1 | 0.6004 | 0.4622 | 0.5313 | 0.9000 | 1.0000 |  |
| Ranking | 1 | common_term_share | 0.15 | 0.6091 | 0.4647 | 0.5369 | 0.9000 | 1.0000 |  |
| Ranking | 1 | common_term_share | 0.25 | 0.6107 | 0.4659 | 0.5383 | 0.9000 | 1.0000 |  |
| Ranking | 1 | common_term_share | 0.4 | 0.6128 | 0.4665 | 0.5396 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 4 | 0.5564 | 0.4561 | 0.5063 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 6 | 0.5900 | 0.4660 | 0.5280 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 8 | 0.6102 | 0.4659 | 0.5381 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 12 | 0.6107 | 0.4659 | 0.5383 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 16 | 0.6134 | 0.4659 | 0.5396 | 0.9000 | 1.0000 |  |
| Ranking | 1 | max_query_terms | 24 | 0.6137 | 0.4659 | 0.5398 | 0.9000 | 1.0000 |  |
| Ranking | 1 | min_prefix_chars | 3 | 0.6085 | 0.4665 | 0.5375 | 0.9000 | 1.0000 |  |
| Ranking | 1 | min_prefix_chars | 4 | 0.6107 | 0.4659 | 0.5383 | 0.9000 | 1.0000 |  |
| Ranking | 1 | min_prefix_chars | 5 | 0.6122 | 0.4671 | 0.5397 | 0.9000 | 1.0000 |  |
| Ranking | 1 | min_prefix_chars | 6 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 | yes |
| Ranking | 1 | min_prefix_chars | 100 | 0.6142 | 0.4679 | 0.5410 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 0 | 0.6136 | 0.4672 | 0.5404 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 0.1 | 0.6136 | 0.4674 | 0.5405 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 0.25 | 0.6136 | 0.4674 | 0.5405 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 0.5 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 0.75 | 0.6112 | 0.4679 | 0.5395 | 0.9000 | 1.0000 |  |
| Ranking | 1 | prefix_weight | 1 | 0.6120 | 0.4683 | 0.5401 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.exact | 0.5 | 0.6149 | 0.4680 | 0.5414 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.exact | 1 | 0.6148 | 0.4679 | 0.5414 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.exact | 2 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.exact | 3 | 0.6128 | 0.4679 | 0.5404 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.exact | 4 | 0.6129 | 0.4679 | 0.5404 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 0.1 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 0.25 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 0.5 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 1 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 2 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | columns.author | 4 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | weights.recency | 0 | 0.6144 | 0.4685 | 0.5414 | 0.9000 | 1.0000 |  |
| Ranking | 1 | weights.recency | 0.02 | 0.6142 | 0.4686 | 0.5414 | 0.9000 | 1.0000 |  |
| Ranking | 1 | weights.recency | 0.05 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 1 | weights.recency | 0.1 | 0.6032 | 0.4566 | 0.5299 | 0.9000 | 1.0000 |  |
| Ranking | 1 | weights.recency | 0.2 | 0.5861 | 0.4272 | 0.5066 | 0.9125 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0 | 0.5153 | 0.5058 | 0.5106 | 0.9125 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.1 | 0.5339 | 0.4983 | 0.5161 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.2 | 0.5453 | 0.4970 | 0.5212 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.3 | 0.5618 | 0.4924 | 0.5271 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.4 | 0.5770 | 0.4885 | 0.5327 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.5 | 0.5854 | 0.4827 | 0.5341 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.6 | 0.6024 | 0.4765 | 0.5395 | 0.9250 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.75 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 2 | length_penalty | 0.9 | 0.6291 | 0.4559 | 0.5425 | 0.9000 | 1.0000 |  |
| Ranking | 2 | saturation | 0.4 | 0.6069 | 0.4881 | 0.5475 | 0.9250 | 1.0000 |  |
| Ranking | 2 | saturation | 0.6 | 0.6108 | 0.4794 | 0.5451 | 0.9250 | 1.0000 |  |
| Ranking | 2 | saturation | 0.9 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 | yes |
| Ranking | 2 | saturation | 1.2 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 2 | saturation | 1.5 | 0.6120 | 0.4621 | 0.5371 | 0.9000 | 1.0000 |  |
| Ranking | 2 | saturation | 2 | 0.6129 | 0.4548 | 0.5338 | 0.9000 | 1.0000 |  |
| Ranking | 2 | saturation | 3 | 0.6072 | 0.4416 | 0.5244 | 0.9000 | 1.0000 |  |
| Ranking | 2 | common_term_share | 0.05 | 0.6024 | 0.4564 | 0.5294 | 0.8875 | 1.0000 |  |
| Ranking | 2 | common_term_share | 0.1 | 0.6098 | 0.4692 | 0.5395 | 0.9250 | 1.0000 |  |
| Ranking | 2 | common_term_share | 0.15 | 0.6184 | 0.4731 | 0.5457 | 0.9250 | 1.0000 |  |
| Ranking | 2 | common_term_share | 0.25 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | common_term_share | 0.4 | 0.6214 | 0.4746 | 0.5480 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 4 | 0.5575 | 0.4650 | 0.5113 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 6 | 0.5924 | 0.4739 | 0.5332 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 8 | 0.6106 | 0.4739 | 0.5422 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 12 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 16 | 0.6181 | 0.4739 | 0.5460 | 0.9250 | 1.0000 |  |
| Ranking | 2 | max_query_terms | 24 | 0.6189 | 0.4739 | 0.5464 | 0.9250 | 1.0000 |  |
| Ranking | 2 | min_prefix_chars | 3 | 0.6064 | 0.4731 | 0.5397 | 0.9250 | 1.0000 |  |
| Ranking | 2 | min_prefix_chars | 4 | 0.6076 | 0.4716 | 0.5396 | 0.9250 | 1.0000 |  |
| Ranking | 2 | min_prefix_chars | 5 | 0.6187 | 0.4730 | 0.5458 | 0.9250 | 1.0000 |  |
| Ranking | 2 | min_prefix_chars | 6 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | min_prefix_chars | 100 | 0.6186 | 0.4740 | 0.5463 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 0 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 0.1 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 0.25 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 0.5 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 0.75 | 0.6186 | 0.4742 | 0.5464 | 0.9250 | 1.0000 |  |
| Ranking | 2 | prefix_weight | 1 | 0.6178 | 0.4741 | 0.5459 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.exact | 0.5 | 0.6197 | 0.4740 | 0.5468 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.exact | 1 | 0.6200 | 0.4739 | 0.5469 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.exact | 2 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.exact | 3 | 0.6187 | 0.4739 | 0.5463 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.exact | 4 | 0.6181 | 0.4739 | 0.5460 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 0.1 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 0.25 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 0.5 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 1 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 2 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | columns.author | 4 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | weights.recency | 0 | 0.6177 | 0.4745 | 0.5461 | 0.9250 | 1.0000 |  |
| Ranking | 2 | weights.recency | 0.02 | 0.6175 | 0.4746 | 0.5461 | 0.9250 | 1.0000 |  |
| Ranking | 2 | weights.recency | 0.05 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 2 | weights.recency | 0.1 | 0.6097 | 0.4612 | 0.5354 | 0.9250 | 1.0000 |  |
| Ranking | 2 | weights.recency | 0.2 | 0.5939 | 0.4308 | 0.5124 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0 | 0.5292 | 0.5083 | 0.5188 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.1 | 0.5388 | 0.4989 | 0.5189 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.2 | 0.5534 | 0.4971 | 0.5253 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.3 | 0.5695 | 0.4937 | 0.5316 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.4 | 0.5812 | 0.4903 | 0.5358 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.5 | 0.5856 | 0.4876 | 0.5366 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.6 | 0.6039 | 0.4804 | 0.5421 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.75 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | length_penalty | 0.9 | 0.6227 | 0.4645 | 0.5436 | 0.9000 | 1.0000 |  |
| Ranking | 3 | saturation | 0.4 | 0.6069 | 0.4881 | 0.5475 | 0.9250 | 1.0000 |  |
| Ranking | 3 | saturation | 0.6 | 0.6108 | 0.4794 | 0.5451 | 0.9250 | 1.0000 |  |
| Ranking | 3 | saturation | 0.9 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | saturation | 1.2 | 0.6136 | 0.4679 | 0.5407 | 0.9000 | 1.0000 |  |
| Ranking | 3 | saturation | 1.5 | 0.6120 | 0.4621 | 0.5371 | 0.9000 | 1.0000 |  |
| Ranking | 3 | saturation | 2 | 0.6129 | 0.4548 | 0.5338 | 0.9000 | 1.0000 |  |
| Ranking | 3 | saturation | 3 | 0.6072 | 0.4416 | 0.5244 | 0.9000 | 1.0000 |  |
| Ranking | 3 | common_term_share | 0.05 | 0.6024 | 0.4564 | 0.5294 | 0.8875 | 1.0000 |  |
| Ranking | 3 | common_term_share | 0.1 | 0.6098 | 0.4692 | 0.5395 | 0.9250 | 1.0000 |  |
| Ranking | 3 | common_term_share | 0.15 | 0.6184 | 0.4731 | 0.5457 | 0.9250 | 1.0000 |  |
| Ranking | 3 | common_term_share | 0.25 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | common_term_share | 0.4 | 0.6214 | 0.4746 | 0.5480 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 4 | 0.5575 | 0.4650 | 0.5113 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 6 | 0.5924 | 0.4739 | 0.5332 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 8 | 0.6106 | 0.4739 | 0.5422 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 12 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 16 | 0.6181 | 0.4739 | 0.5460 | 0.9250 | 1.0000 |  |
| Ranking | 3 | max_query_terms | 24 | 0.6189 | 0.4739 | 0.5464 | 0.9250 | 1.0000 |  |
| Ranking | 3 | min_prefix_chars | 3 | 0.6064 | 0.4731 | 0.5397 | 0.9250 | 1.0000 |  |
| Ranking | 3 | min_prefix_chars | 4 | 0.6076 | 0.4716 | 0.5396 | 0.9250 | 1.0000 |  |
| Ranking | 3 | min_prefix_chars | 5 | 0.6187 | 0.4730 | 0.5458 | 0.9250 | 1.0000 |  |
| Ranking | 3 | min_prefix_chars | 6 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | min_prefix_chars | 100 | 0.6186 | 0.4740 | 0.5463 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 0 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 0.1 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 0.25 | 0.6194 | 0.4737 | 0.5466 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 0.5 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 0.75 | 0.6186 | 0.4742 | 0.5464 | 0.9250 | 1.0000 |  |
| Ranking | 3 | prefix_weight | 1 | 0.6178 | 0.4741 | 0.5459 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.exact | 0.5 | 0.6197 | 0.4740 | 0.5468 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.exact | 1 | 0.6200 | 0.4739 | 0.5469 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.exact | 2 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.exact | 3 | 0.6187 | 0.4739 | 0.5463 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.exact | 4 | 0.6181 | 0.4739 | 0.5460 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 0.1 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 0.25 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 0.5 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 1 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 2 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | columns.author | 4 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | weights.recency | 0 | 0.6177 | 0.4745 | 0.5461 | 0.9250 | 1.0000 |  |
| Ranking | 3 | weights.recency | 0.02 | 0.6175 | 0.4746 | 0.5461 | 0.9250 | 1.0000 |  |
| Ranking | 3 | weights.recency | 0.05 | 0.6194 | 0.4739 | 0.5467 | 0.9250 | 1.0000 |  |
| Ranking | 3 | weights.recency | 0.1 | 0.6097 | 0.4612 | 0.5354 | 0.9250 | 1.0000 |  |
| Ranking | 3 | weights.recency | 0.2 | 0.5939 | 0.4308 | 0.5124 | 0.9250 | 1.0000 |  |
| Passages | 1 | passages.target_max | 450 | 0.6573 | 0.5461 | 0.6017 | 0.9250 | 0.6364 |  |
| Passages | 1 | passages.target_max | 675 | 0.6624 | 0.5461 | 0.6042 | 0.9250 | 0.9091 |  |
| Passages | 1 | passages.target_max | 900 | 0.6649 | 0.5461 | 0.6055 | 0.9250 | 1.0000 |  |
| Passages | 1 | passages.target_max | 1350 | 0.6617 | 0.5461 | 0.6039 | 0.9000 | 1.0000 |  |
| Passages | 1 | passages.target_max | 1800 | 0.6555 | 0.5461 | 0.6008 | 0.9000 | 1.0000 |  |
| Passages | 1 | passages.target_max | 2700 | 0.6424 | 0.5461 | 0.5942 | 0.9000 | 1.0000 |  |
| Delivery | 1 | per_source | 1 | 0.4932 | 0.4279 | 0.4605 | 0.8500 | 1.0000 |  |
| Delivery | 1 | per_source | 2 | 0.6515 | 0.5454 | 0.5985 | 0.9250 | 1.0000 |  |
| Delivery | 1 | per_source | 3 | 0.6946 | 0.5928 | 0.6437 | 0.9250 | 1.0000 |  |
| Delivery | 1 | per_source | 4 | 0.7122 | 0.6097 | 0.6609 | 0.9250 | 1.0000 |  |
| Delivery | 1 | per_source | 6 | 0.7041 | 0.6170 | 0.6605 | 0.9250 | 1.0000 |  |
| Delivery | 1 | per_source | 8 | 0.7104 | 0.6183 | 0.6643 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 0 | 0.6179 | 0.4746 | 0.5462 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 0.1 | 0.6201 | 0.4747 | 0.5474 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 0.25 | 0.6239 | 0.4747 | 0.5493 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 0.5 | 0.6258 | 0.4683 | 0.5471 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 0.75 | 0.6293 | 0.4600 | 0.5446 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 1 | 0.6285 | 0.4501 | 0.5393 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 1.5 | 0.6179 | 0.4358 | 0.5269 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 2 | 2 | 0.6106 | 0.4273 | 0.5189 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 0 | 0.6176 | 0.4743 | 0.5459 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 0.1 | 0.6197 | 0.4746 | 0.5472 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 0.25 | 0.6242 | 0.4734 | 0.5488 | 0.9250 | 1.0000 | yes |
| Fusion | 1 | weights.dense with rrf.k 5 | 0.5 | 0.6290 | 0.4642 | 0.5466 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 0.75 | 0.6300 | 0.4543 | 0.5422 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 1 | 0.6287 | 0.4473 | 0.5380 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 1.5 | 0.6170 | 0.4305 | 0.5238 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 5 | 2 | 0.6100 | 0.4223 | 0.5162 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 0 | 0.6176 | 0.4744 | 0.5460 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 0.1 | 0.6205 | 0.4750 | 0.5477 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 0.25 | 0.6258 | 0.4701 | 0.5480 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 0.5 | 0.6296 | 0.4599 | 0.5447 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 0.75 | 0.6290 | 0.4498 | 0.5394 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 1 | 0.6279 | 0.4402 | 0.5341 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 1.5 | 0.6179 | 0.4251 | 0.5215 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 10 | 2 | 0.6088 | 0.4154 | 0.5121 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 0 | 0.6176 | 0.4744 | 0.5460 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 0.1 | 0.6218 | 0.4732 | 0.5475 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 0.25 | 0.6287 | 0.4648 | 0.5467 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 0.5 | 0.6291 | 0.4526 | 0.5409 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 0.75 | 0.6277 | 0.4411 | 0.5344 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 1 | 0.6265 | 0.4322 | 0.5294 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 1.5 | 0.6180 | 0.4158 | 0.5169 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 20 | 2 | 0.6096 | 0.4055 | 0.5076 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 0 | 0.6176 | 0.4728 | 0.5452 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 0.1 | 0.6258 | 0.4698 | 0.5478 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 0.25 | 0.6300 | 0.4578 | 0.5439 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 0.5 | 0.6287 | 0.4428 | 0.5358 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 0.75 | 0.6263 | 0.4306 | 0.5285 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 1 | 0.6243 | 0.4207 | 0.5225 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 1.5 | 0.6178 | 0.4069 | 0.5123 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 40 | 2 | 0.6099 | 0.3996 | 0.5048 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 0 | 0.6192 | 0.4739 | 0.5466 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 0.1 | 0.6265 | 0.4671 | 0.5468 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 0.25 | 0.6305 | 0.4547 | 0.5426 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 0.5 | 0.6284 | 0.4371 | 0.5327 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 0.75 | 0.6260 | 0.4248 | 0.5254 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 1 | 0.6238 | 0.4172 | 0.5205 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 1.5 | 0.6182 | 0.4054 | 0.5118 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 60 | 2 | 0.6107 | 0.3987 | 0.5047 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 0 | 0.6148 | 0.4682 | 0.5415 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 0.1 | 0.6259 | 0.4596 | 0.5427 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 0.25 | 0.6281 | 0.4457 | 0.5369 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 0.5 | 0.6288 | 0.4287 | 0.5288 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 0.75 | 0.6245 | 0.4190 | 0.5218 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 1 | 0.6226 | 0.4129 | 0.5177 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 1.5 | 0.6173 | 0.4016 | 0.5095 | 0.9250 | 1.0000 |  |
| Fusion | 1 | weights.dense with rrf.k 100 | 2 | 0.6097 | 0.3964 | 0.5030 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 0 | 0.6176 | 0.4743 | 0.5459 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 0.1 | 0.6176 | 0.4744 | 0.5460 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 0.25 | 0.6176 | 0.4747 | 0.5461 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 0.5 | 0.6176 | 0.4749 | 0.5462 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 1 | 0.6176 | 0.4628 | 0.5402 | 0.9250 | 1.0000 |  |
| Graph | 1 | weights.graph | 2 | 0.6176 | 0.4483 | 0.5329 | 0.9250 | 1.0000 |  |

</details>

Gates on evidence, `Mode::Ask`, `evidence_terms` 2, at least 1 terms: best balance 0.777.

Gates on evidence, `Mode::Ask`, `evidence_terms` 3, at least 1 terms: best balance 0.781.

Gates on evidence, `Mode::Ask`, `evidence_terms` 4, at least 1 terms: best balance 0.789.

Gates on evidence, `Mode::Ask`, `evidence_terms` 5, at least 1 terms: best balance 0.789.

Gates on evidence, `Mode::Ask`, `evidence_terms` 6, at least 1 terms: best balance 0.794.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | fixture found | fixture foreign nothing | fixture, mixed found | fixture, mixed foreign nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.00 | 0.806 | 0.000 | 0.000 | 0.686 | 0.052 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.538 |
| 0.05 | 0.806 | 0.000 | 0.000 | 0.686 | 0.053 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.538 |
| 0.10 | 0.806 | 0.000 | 0.000 | 0.686 | 0.060 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.539 |
| 0.15 | 0.810 | 0.000 | 0.000 | 0.685 | 0.106 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.855 | 0.545 |
| 0.20 | 0.806 | 0.008 | 0.000 | 0.665 | 0.301 | 0.009 | 0.912 | 0.333 | 1.000 | 0.500 | 0.846 | 0.566 |
| 0.25 | 0.797 | 0.044 | 0.000 | 0.643 | 0.536 | 0.026 | 0.887 | 0.400 | 1.000 | 0.500 | 0.832 | 0.601 |
| 0.30 | 0.793 | 0.194 | 0.000 | 0.606 | 0.757 | 0.065 | 0.863 | 0.567 | 1.000 | 0.625 | 0.816 | 0.676 |
| 0.35 | 0.772 | 0.385 | 0.000 | 0.561 | 0.866 | 0.130 | 0.825 | 0.967 | 0.955 | 0.875 | 0.778 | 0.776 |
| 0.40 | 0.726 | 0.544 | 0.067 | 0.523 | 0.929 | 0.203 | 0.800 | 0.967 | 0.955 | 0.875 | 0.751 | 0.790 |
| 0.45 | 0.679 | 0.667 | 0.400 | 0.483 | 0.963 | 0.242 | 0.762 | 0.967 | 0.955 | 0.875 | 0.720 | 0.794 |
| 0.50 | 0.629 | 0.730 | 0.533 | 0.434 | 0.974 | 0.355 | 0.738 | 0.967 | 0.955 | 0.875 | 0.689 | 0.788 |
| 0.55 | 0.570 | 0.817 | 0.800 | 0.377 | 0.985 | 0.442 | 0.688 | 0.967 | 0.909 | 1.000 | 0.636 | 0.789 |
| 0.60 | 0.515 | 0.865 | 0.800 | 0.338 | 0.995 | 0.506 | 0.650 | 1.000 | 0.909 | 1.000 | 0.603 | 0.784 |
| 0.65 | 0.473 | 0.913 | 0.800 | 0.294 | 0.999 | 0.602 | 0.588 | 1.000 | 0.864 | 1.000 | 0.554 | 0.766 |
| 0.70 | 0.435 | 0.948 | 0.867 | 0.265 | 1.000 | 0.654 | 0.550 | 1.000 | 0.818 | 1.000 | 0.517 | 0.752 |
| 0.75 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.487 | 1.000 | 0.773 | 1.000 | 0.463 | 0.729 |
| 0.80 | 0.325 | 0.988 | 0.933 | 0.190 | 1.000 | 0.762 | 0.425 | 1.000 | 0.773 | 1.000 | 0.428 | 0.713 |
| 0.85 | 0.262 | 0.996 | 0.933 | 0.164 | 1.000 | 0.792 | 0.388 | 1.000 | 0.727 | 1.000 | 0.385 | 0.692 |
| 0.90 | 0.228 | 0.996 | 0.933 | 0.147 | 1.000 | 0.823 | 0.388 | 1.000 | 0.727 | 1.000 | 0.372 | 0.686 |
| 0.95 | 0.181 | 1.000 | 0.933 | 0.146 | 1.000 | 0.831 | 0.388 | 1.000 | 0.727 | 1.000 | 0.361 | 0.680 |
| 1.00 | 0.127 | 1.000 | 0.933 | 0.145 | 1.000 | 0.831 | 0.388 | 1.000 | 0.727 | 1.000 | 0.346 | 0.673 |

Gates on evidence, `Mode::Inject`, `evidence_terms` 6, at least 1 terms: best balance 0.794.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | fixture found | fixture foreign nothing | fixture, mixed found | fixture, mixed foreign nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.00 | 0.806 | 0.000 | 0.000 | 0.686 | 0.052 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.538 |
| 0.05 | 0.806 | 0.000 | 0.000 | 0.686 | 0.053 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.538 |
| 0.10 | 0.806 | 0.000 | 0.000 | 0.686 | 0.060 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.854 | 0.539 |
| 0.15 | 0.810 | 0.000 | 0.000 | 0.685 | 0.106 | 0.000 | 0.925 | 0.333 | 1.000 | 0.500 | 0.855 | 0.545 |
| 0.20 | 0.806 | 0.008 | 0.000 | 0.665 | 0.301 | 0.009 | 0.912 | 0.333 | 1.000 | 0.500 | 0.846 | 0.566 |
| 0.25 | 0.797 | 0.044 | 0.000 | 0.643 | 0.536 | 0.026 | 0.887 | 0.400 | 1.000 | 0.500 | 0.832 | 0.601 |
| 0.30 | 0.793 | 0.194 | 0.000 | 0.606 | 0.757 | 0.065 | 0.863 | 0.567 | 1.000 | 0.625 | 0.816 | 0.676 |
| 0.35 | 0.772 | 0.385 | 0.000 | 0.561 | 0.866 | 0.130 | 0.825 | 0.967 | 0.955 | 0.875 | 0.778 | 0.776 |
| 0.40 | 0.726 | 0.544 | 0.067 | 0.523 | 0.929 | 0.203 | 0.800 | 0.967 | 0.955 | 0.875 | 0.751 | 0.790 |
| 0.45 | 0.679 | 0.667 | 0.400 | 0.483 | 0.963 | 0.242 | 0.762 | 0.967 | 0.955 | 0.875 | 0.720 | 0.794 |
| 0.50 | 0.629 | 0.730 | 0.533 | 0.434 | 0.974 | 0.355 | 0.738 | 0.967 | 0.955 | 0.875 | 0.689 | 0.788 |
| 0.55 | 0.570 | 0.817 | 0.800 | 0.377 | 0.985 | 0.442 | 0.688 | 0.967 | 0.909 | 1.000 | 0.636 | 0.789 |
| 0.60 | 0.515 | 0.865 | 0.800 | 0.338 | 0.995 | 0.506 | 0.650 | 1.000 | 0.909 | 1.000 | 0.603 | 0.784 |
| 0.65 | 0.473 | 0.913 | 0.800 | 0.294 | 0.999 | 0.602 | 0.588 | 1.000 | 0.864 | 1.000 | 0.554 | 0.766 |
| 0.70 | 0.435 | 0.948 | 0.867 | 0.265 | 1.000 | 0.654 | 0.550 | 1.000 | 0.818 | 1.000 | 0.517 | 0.752 |
| 0.75 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.487 | 1.000 | 0.773 | 1.000 | 0.463 | 0.729 |
| 0.80 | 0.325 | 0.988 | 0.933 | 0.190 | 1.000 | 0.762 | 0.425 | 1.000 | 0.773 | 1.000 | 0.428 | 0.713 |
| 0.85 | 0.262 | 0.996 | 0.933 | 0.164 | 1.000 | 0.792 | 0.388 | 1.000 | 0.727 | 1.000 | 0.385 | 0.692 |
| 0.90 | 0.228 | 0.996 | 0.933 | 0.147 | 1.000 | 0.823 | 0.388 | 1.000 | 0.727 | 1.000 | 0.372 | 0.686 |
| 0.95 | 0.181 | 1.000 | 0.933 | 0.146 | 1.000 | 0.831 | 0.388 | 1.000 | 0.727 | 1.000 | 0.361 | 0.680 |
| 1.00 | 0.127 | 1.000 | 0.933 | 0.145 | 1.000 | 0.831 | 0.388 | 1.000 | 0.727 | 1.000 | 0.346 | 0.673 |

Gates on evidence, `Mode::Inject`, `evidence_terms` 6, at least 2 terms: best balance 0.743.

Gates on evidence, `Mode::Inject`, `evidence_terms` 6, at least 3 terms: best balance 0.660.

Gates on similarity, minishlab/potion-retrieval-32M, `Mode::Ask`, `evidence_terms` 6, at least 1 terms: best balance 0.407.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.20 | 0.840 | 0.000 | 0.000 | 0.685 | 0.071 | 0.000 | 0.762 | 0.399 |
| 0.25 | 0.840 | 0.000 | 0.000 | 0.684 | 0.096 | 0.000 | 0.762 | 0.405 |
| 0.30 | 0.840 | 0.000 | 0.000 | 0.684 | 0.105 | 0.000 | 0.762 | 0.407 |
| 0.35 | 0.840 | 0.000 | 0.000 | 0.680 | 0.105 | 0.000 | 0.760 | 0.406 |
| 0.40 | 0.840 | 0.000 | 0.000 | 0.683 | 0.105 | 0.000 | 0.761 | 0.407 |
| 0.45 | 0.840 | 0.000 | 0.000 | 0.681 | 0.105 | 0.000 | 0.760 | 0.407 |
| 0.50 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.55 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.60 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.65 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.70 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.75 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.80 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.85 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.90 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 0.95 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 1.00 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |
| 1.05 | 0.840 | 0.000 | 0.000 | 0.681 | 0.106 | 0.000 | 0.760 | 0.407 |

Gates on similarity, minishlab/potion-retrieval-32M, `Mode::Inject`, `evidence_terms` 6, at least 1 terms: best balance 0.684.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.20 | 0.882 | 0.020 | 0.000 | 0.573 | 0.249 | 0.000 | 0.727 | 0.431 |
| 0.25 | 0.861 | 0.167 | 0.000 | 0.529 | 0.516 | 0.004 | 0.695 | 0.518 |
| 0.30 | 0.823 | 0.349 | 0.133 | 0.455 | 0.768 | 0.013 | 0.639 | 0.599 |
| 0.35 | 0.806 | 0.560 | 0.133 | 0.381 | 0.885 | 0.056 | 0.593 | 0.658 |
| 0.40 | 0.726 | 0.687 | 0.333 | 0.321 | 0.947 | 0.113 | 0.524 | 0.670 |
| 0.45 | 0.654 | 0.833 | 0.533 | 0.265 | 0.982 | 0.225 | 0.459 | 0.684 |
| 0.50 | 0.565 | 0.901 | 0.667 | 0.245 | 0.996 | 0.390 | 0.405 | 0.677 |
| 0.55 | 0.511 | 0.937 | 0.733 | 0.235 | 0.997 | 0.571 | 0.373 | 0.670 |
| 0.60 | 0.456 | 0.956 | 0.867 | 0.228 | 1.000 | 0.649 | 0.342 | 0.660 |
| 0.65 | 0.409 | 0.976 | 0.867 | 0.226 | 1.000 | 0.701 | 0.318 | 0.653 |
| 0.70 | 0.380 | 0.980 | 0.933 | 0.226 | 1.000 | 0.719 | 0.303 | 0.646 |
| 0.75 | 0.371 | 0.980 | 0.933 | 0.226 | 1.000 | 0.719 | 0.299 | 0.644 |
| 0.80 | 0.371 | 0.980 | 0.933 | 0.226 | 1.000 | 0.719 | 0.299 | 0.644 |
| 0.85 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 0.90 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 0.95 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 1.00 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 1.05 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |

Gates on similarity, Snowflake/snowflake-arctic-embed-xs, `Mode::Ask`, `evidence_terms` 6, at least 1 terms: best balance 0.402.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.20 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.25 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.30 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.35 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.40 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.45 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.50 | 0.814 | 0.000 | 0.000 | 0.693 | 0.000 | 0.000 | 0.754 | 0.377 |
| 0.55 | 0.814 | 0.000 | 0.000 | 0.692 | 0.035 | 0.000 | 0.753 | 0.385 |
| 0.60 | 0.814 | 0.000 | 0.000 | 0.692 | 0.100 | 0.000 | 0.753 | 0.402 |
| 0.65 | 0.814 | 0.000 | 0.000 | 0.685 | 0.106 | 0.000 | 0.750 | 0.401 |
| 0.70 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 0.75 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 0.80 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 0.85 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 0.90 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 0.95 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 1.00 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |
| 1.05 | 0.814 | 0.000 | 0.000 | 0.686 | 0.106 | 0.000 | 0.750 | 0.402 |

Gates on similarity, Snowflake/snowflake-arctic-embed-xs, `Mode::Inject`, `evidence_terms` 6, at least 1 terms: best balance 0.671.

| gate | longmemeval found | longmemeval foreign nothing | longmemeval unanswerable nothing | locomo found | locomo foreign nothing | locomo unanswerable nothing | mean found | balance |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.20 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.25 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.30 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.35 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.40 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.45 | 0.823 | 0.000 | 0.000 | 0.636 | 0.000 | 0.000 | 0.729 | 0.365 |
| 0.50 | 0.823 | 0.000 | 0.000 | 0.635 | 0.005 | 0.000 | 0.729 | 0.366 |
| 0.55 | 0.806 | 0.060 | 0.000 | 0.610 | 0.150 | 0.004 | 0.708 | 0.406 |
| 0.60 | 0.730 | 0.393 | 0.067 | 0.492 | 0.710 | 0.017 | 0.611 | 0.581 |
| 0.65 | 0.620 | 0.762 | 0.533 | 0.319 | 0.983 | 0.208 | 0.469 | 0.671 |
| 0.70 | 0.477 | 0.917 | 0.733 | 0.239 | 1.000 | 0.550 | 0.358 | 0.658 |
| 0.75 | 0.409 | 0.968 | 0.933 | 0.225 | 1.000 | 0.706 | 0.317 | 0.651 |
| 0.80 | 0.380 | 0.976 | 0.933 | 0.225 | 1.000 | 0.719 | 0.302 | 0.645 |
| 0.85 | 0.371 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.298 | 0.644 |
| 0.90 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 0.95 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 1.00 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |
| 1.05 | 0.367 | 0.980 | 0.933 | 0.225 | 1.000 | 0.719 | 0.296 | 0.643 |

Similarity threshold for minishlab/potion-retrieval-32M in `Mode::Ask`: none.

Similarity threshold for minishlab/potion-retrieval-32M in `Mode::Inject`: 0.60.

Similarity threshold for Snowflake/snowflake-arctic-embed-xs in `Mode::Ask`: none.

Similarity threshold for Snowflake/snowflake-arctic-embed-xs in `Mode::Inject`: 0.75.

### Fixtures

- Commit: `8c368b13d5`, sources `d9acae1cc99cf022`
- Date: 2026-12-24
- Machine: Apple M5 Ultra, 30 cores, 96 GiB, macOS 27.2.1
- Compiler: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)

| corpus | vectors | settings | ask recall@5 | ask first | documents recall@5 | documents first | ask nothing | inject recall@5 | inject nothing |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| fixture | none | untuned | 0.900 | 0.750 | 0.949 | 0.898 | 0.400 | 0.688 | 1.000 |
| fixture | none | current | 0.925 | 0.750 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture | none | current, per_source 2 | 0.925 | 0.750 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture | none | current, k 60 | 0.925 | 0.750 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture | none | current, dense 1 | 0.925 | 0.750 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture | none | current, k 60, dense 1 | 0.925 | 0.750 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | untuned | 0.925 | 0.700 | 0.983 | 0.831 | 0.400 | 0.688 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | current | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | current, per_source 2 | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | current, k 60 | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | current, dense 1 | 0.925 | 0.725 | 0.983 | 0.864 | 0.333 | 0.487 | 1.000 |
| fixture | minishlab/potion-retrieval-32M | current, k 60, dense 1 | 0.925 | 0.725 | 0.983 | 0.864 | 0.333 | 0.487 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | untuned | 0.925 | 0.713 | 0.983 | 0.881 | 0.400 | 0.688 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | current | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | current, per_source 2 | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | current, k 60 | 0.925 | 0.762 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | current, dense 1 | 0.925 | 0.738 | 0.983 | 0.915 | 0.333 | 0.487 | 1.000 |
| fixture | Snowflake/snowflake-arctic-embed-xs | current, k 60, dense 1 | 0.925 | 0.725 | 0.983 | 0.898 | 0.333 | 0.487 | 1.000 |
| fixture, mixed | none | untuned | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.545 | 1.000 |
| fixture, mixed | none | current | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | none | current, per_source 2 | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | none | current, k 60 | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | none | current, dense 1 | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | none | current, k 60, dense 1 | 1.000 | 0.864 | 1.000 | 0.833 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | untuned | 1.000 | 0.955 | 1.000 | 0.944 | 0.500 | 0.545 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | current | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | current, per_source 2 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | current, k 60 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | current, dense 1 | 1.000 | 0.955 | 1.000 | 0.944 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | minishlab/potion-retrieval-32M | current, k 60, dense 1 | 1.000 | 0.955 | 1.000 | 0.944 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | untuned | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.545 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | current | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | current, per_source 2 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | current, k 60 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | current, dense 1 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |
| fixture, mixed | Snowflake/snowflake-arctic-embed-xs | current, k 60, dense 1 | 1.000 | 0.909 | 1.000 | 0.889 | 0.500 | 0.773 | 1.000 |

### Speed

- Commit: `d542534a1f`, sources `ad2776928f5d9fb3`
- Date: 2026-12-24
- Machine: Apple M5 Ultra, 30 cores, 96 GiB, macOS 27.2.1
- Compiler: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)

Latencies are p50 / p95 / p99 in milliseconds.

| passages | system | ingest, passages/s | in batches, passages/s | text, MiB | file, MiB | short query | long query |
|---:|---|---:|---:|---:|---:|---:|---:|
| 10000 | memoryd | 13103 | 16834 | 6 | 18 | 0.45 / 2.28 / 9.18 | 3.15 / 5.85 / 6.33 |
| 10000 | FTS5 baseline | 37277 | 82575 | 6 | 15 | 2.84 / 4.25 / 4.68 | 10.80 / 14.87 / 16.13 |
| 100000 | memoryd | 11027 | 14933 | 58 | 127 | 3.96 / 23.33 / 64.33 | 28.19 / 58.86 / 66.09 |
| 100000 | FTS5 baseline | 28435 | 63789 | 58 | 105 | 29.67 / 46.22 / 50.09 | 108.74 / 149.61 / 161.79 |
| 1000000 | memoryd | 10324 | 13960 | 584 | 1204 | 34.74 / 169.08 / 329.91 | 196.53 / 244.88 / 259.65 |
| 1000000 | FTS5 baseline | 24531 | 49755 | 584 | 979 | 307.02 / 478.89 / 516.85 | 1087.48 / 1490.57 / 1616.67 |

| passages | vectors stored/s | file with vectors, MiB | first dense search, ms | dense search |
|---:|---:|---:|---:|---:|
| 10000 | 136847 | 40 | 6.0 | 0.33 / 0.35 / 0.36 |
| 100000 | 130792 | 324 | 58.9 | 1.36 / 1.44 / 1.46 |
| 1000000 | 129632 | 3164 | 596.3 | 11.69 / 11.87 / 12.00 |

<!-- results: end -->
