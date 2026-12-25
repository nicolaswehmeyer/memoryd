# Benchmarks

What memoryd finds, how fast it is, and how to repeat both. Every number below was written by `memoryd-bench`, the
crate in `bench/`, together with the commit, the settings and the machine.

## Findings

Commit `96b82c0`, on the half of the questions on which no setting was chosen:

| | sessions all@5 | turns share@10 | turns nDCG@10 |
|---|---:|---:|---:|
| LoCoMo, plain FTS5 over raw turns | 0.686 | 0.486 | 0.357 |
| LoCoMo, words only | 0.786 | 0.692 | 0.559 |
| LoCoMo, with bge-small | 0.808 | 0.763 | 0.596 |
| LongMemEval, plain FTS5 over raw turns | 0.828 | 0.770 | 0.641 |
| LongMemEval, words only | 0.871 | 0.826 | 0.686 |
| LongMemEval, with bge-small | 0.940 | 0.866 | 0.707 |

- **Without vectors memoryd finds more than plain FTS5** on both benchmarks. All six differences are outside their 95%
  intervals of chance. The gain is large on LoCoMo, with its short turns, and small on LongMemEval.
- **Vectors of bge-small add to that** on both. Only the gain in nDCG@10 on LongMemEval, 0.022, could be chance.
- **Smaller models add less or nothing.** The static model helps on LongMemEval and costs LoCoMo 0.024 of share@10 and
  0.043 of nDCG@10. arctic-embed-xs gains on both, mostly less than bge-small.
- **Vectors alone are worse than words and vectors**, with each of the three models.
- **Recency adds nothing** on either benchmark.
- **The graph** finds all evidence sessions of LoCoMo a little more often (0.793 against 0.786) and changes nothing
  for turns. All it knows here is who spoke in which session. What stated facts are worth, neither benchmark can say.
- **memoryd stores more slowly than plain FTS5** and its files are larger, but from 10,000 passages on it searches
  faster by words, see [Speed](#speed). A search with vectors also takes the time to embed the question. On the small
  histories of the benchmarks plain FTS5 is faster.

The reranker, other memory systems and answers written by a model are in [comparison.md](comparison.md).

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

- `run --dense --rerank` also measures the arm with a reranker, which takes much longer.
- `run --untuned <file>` also measures the settings in a file, in the format that `settings` prints.
- `tune --dense` repeats the search for the constants, from the current defaults on or from `--start <file>`, and
  records every setting it tried in `tuning.json`.
- `fixtures --untuned <file>` compares the defaults with other settings on the corpora in `tests/fixtures`.
- `speed` measures generated text of 10,000, 100,000 and 1,000,000 passages, with `--rerank` also a reranker.
- `report <folder>` prints the tables of a results folder; `--into docs/benchmarks.md` writes them into this file.

Results are written to `bench/results/<date>-<commit>/`. The JSON files hold everything the tables show.
`questions.jsonl` has the metrics of every single question and is not committed. Apart from the times, `run` gives the
same numbers again. In `fixtures`, where hits have equal scores, one question can move between first and second place
from run to run. A folder can hold files from more than one commit, as [its README](../bench/results/README.md) says: in
the one used here, `tuning.json` is from commit `ebf46150e6`, and its table names it too. The commit of the other
tables, `9d43729`, has the library of `96b82c0`; only the harness, the bindings and documents changed in between. No key
or paid service is needed for anything on this page.

## Setup

- **Ingest.** Every history gets a new store. A session is a conversation, a message a turn. Sessions are stored in
  the order of their dates. All turns have the time of their session, because the datasets give no other. Source ids
  are numbers; the ids of LongMemEval would show which sessions hold the evidence.
- **LoCoMo** turns have the speaker as author. The caption of a shared picture is part of the text, as in the
  retrieval code of the benchmark.
- **Split.** A question belongs to the development half if the first byte of the SHA-256 of its id is below 128, else
  to the test half. A question of LongMemEval and its variant without an answer (`_abs`) are in the same half.
  Constants are chosen on the development half. The questions of one LoCoMo conversation are in both halves, so the
  halves share text, but not questions.

### Arms

- **FTS5 baseline**: raw turns in an SQLite FTS5 table with the default tokenizer and the default `bm25()`. The words
  of the question are joined by `OR`. No stemming, no stop words, no gate. It does not use the library.
- **lexical**, **lexical + recency**: these channels of the library alone.
- **words**: the library with its defaults and without vectors. Besides the two above it uses the days a question
  names and the turns beside a hit.
- **words + graph**, LoCoMo only: every speaker is an entity, every session an entity named by its date, and every
  turn an observation that its speaker took part in the session. That is all the dataset states. No model invents
  facts.
- **words + static**: vectors of [potion-retrieval-32M](https://huggingface.co/minishlab/potion-retrieval-32M) (MIT,
  revision `6fc8051fab2a`, 512 dimensions), which averages one vector for each word.
- **words + arctic-embed-xs**: vectors of
  [snowflake-arctic-embed-xs](https://huggingface.co/Snowflake/snowflake-arctic-embed-xs) (Apache-2.0, revision
  `d8c86521100d`, 384 dimensions), six layers and 22 million parameters.
- **words + bge-small**: vectors of [bge-small-en-v1.5](https://huggingface.co/BAAI/bge-small-en-v1.5) (MIT, revision
  `5c38ec7c405e`, 384 dimensions), twelve layers and 33 million parameters. Larger models are untested.
- **static only**, **arctic-embed-xs only**, **bge-small only**: the same vectors without the other channels.
- **order only**: vectors change the order of what words found and find nothing themselves.
- **RRF**: reciprocal rank fusion with `k = 5` instead of the weighted sum, which is the default.

With vectors, the nearest passages are results even if they share no word with the question; that is the default of
the library. So the arms with vectors, other than "order only", always return something.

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
- **ask, inject**: a search with a budget of 4000 characters and otherwise default settings. The library then returns
  any number of hits that fit. `any` and `share` are the evidence turns in the result, `characters` its size,
  `nothing` how often it was empty. **The baseline stops at ten hits**, so on LoCoMo, with its short turns, it uses
  only a third of the budget and this column is unfair to it. `comparison.md` gives plain FTS5 the whole budget: 0.594
  there.
- **foreign nothing**: how often a question about another history of the same benchmark returns nothing.

Differences to the original code of the benchmarks:

- LongMemEval ranks only the turns of the user and leaves out questions whose evidence is in a turn of the assistant.
  Here all turns are stored and ranked, as an application would, and those questions count.
- LongMemEval's nDCG does not discount the second rank, and its session ranking counts a session once per turn. Here
  the usual discount is used and a session counts once.
- LoCoMo counts questions without evidence labels as found. Here they are left out of recall. Labels with several ids
  in one string are taken apart; labels that name no turn are dropped and counted.
- Adversarial questions of LoCoMo ask about something that was said, but attribute it to the wrong person. They have
  evidence and are listed as a type of their own, but are not part of `all answerable`.
- The 30 questions of LongMemEval without an answer are left out of recall, as in the original.

## Tuning

The constants were chosen in two steps, both on the development halves and the fixtures only.

**First step**, with the search of commit `ebf46150e6`. The table below and [Tuning, development
half](#tuning-development-half) have every value that was tried. **Second step**, after the search was reworked: the
weighted sum, vectors that find on their own, the turns beside a hit, dates, and the preference for the speaker a
question names. The settings were chosen on the development halves before the test halves were run. `decisions.md` has
them with the alternatives and what they measured. This step replaced some values of the first: `k` and the weight of
the vectors belong to reciprocal rank fusion, which is no longer the default; the weight of the vectors is 1;
`min_collection` is 1000; `length_penalty` is 1 together with the new `length_prior` of 20.

In the first step, `bench/src/tune.rs` changes one constant at a time to a value of a fixed grid, judged on the
development half, and repeats that until nothing changes. `k` and the weight of the vectors are tried in pairs. A
value is taken only if the mean over both benchmarks rises by 0.002 or more, neither benchmark loses more than 0.002,
and each fixture loses at most one question. Of values within 0.001 of the best, the closest to the current one is
taken.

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

**`per_source` and `k` rest on two conversational benchmarks alone.** The fixtures, which have documents, give the
same numbers with the old and the new values, so they neither contradict nor confirm them. These two are the first to
check again when a benchmark with many documents is added.

**The length penalty was a stalemate.** LongMemEval, with its long turns, prefers more of it and LoCoMo, with its
short ones, less. That is why the second step made it depend on the average length.

**A threshold for vectors alone** (`ask_similarity`, `inject_similarity`) is not set by default. In the first step,
for asking, none was better than having none, with either model. For injecting, 0.6 with the static model and 0.75
with the transformer find more questions on LongMemEval, none on LoCoMo, and still keep 95% of the unrelated ones
silent.

### What injection trades

`Mode::Inject` adds text nobody asked for, so a wrong text costs more than a missing one. The gate is the point with
the most questions found among those that return nothing for at least 95% of the unrelated questions, on both
benchmarks and both fixtures. The table for `Mode::Inject` under [Tuning, development half](#tuning-development-half)
is the whole curve. At the chosen gate the first piece of evidence comes back for about a third of the questions of
LongMemEval and a fifth of those of LoCoMo. A gate of 0.45 would find about twice as many, and bring up something for
a third of the unrelated questions of LongMemEval.

The same 95% cannot be reached for the benchmarks' own unanswerable questions, at any gate. They are close to
something that was said: LongMemEval stops at 0.933, which is 14 of 15, and LoCoMo at 0.831, or 0.879 with three terms
required.

### What was seen before

The test halves are not untouched:

- The harness was built on an earlier version of the library, and the tables of the test half were seen in those trial
  runs. The first step was then tuned on development numbers, and its settings ran on the test half twice, because the
  arms with vectors alone had a mistake in the search with a budget.
- The reworked library ran on it three times: commit `f6183de`, which was the planned run, then `4906079` and
  `96b82c0` after further changes. All three are side by side in
  [comparison.md](comparison.md#the-test-halves-were-evaluated-three-times).
- The tables below are from one more run of the code of `96b82c0`, with more arms. For the same arms it gives the same
  rankings as the third.

Every choice was made on development numbers. Still, the test halves had been seen by then, and an influence cannot be
ruled out.

## Where memoryd is weak

- **Questions that need several pieces.** Multi-hop questions of LoCoMo get 0.443 of their evidence into the first ten
  turns by words and 0.481 with bge-small, open-domain ones 0.328 and 0.418.
- **Questions that share no words with the answer.** Preference questions of LongMemEval have the lowest nDCG@10 of
  all types there without vectors, 0.481. With bge-small it is 0.616, but there are only 19 of these questions.
- **Questions about the wrong person.** For the adversarial questions of LoCoMo the turn that misleads is in 4000
  characters for 0.856 of them by words and for 0.833 with bge-small.
- **Asking is lenient.** `Mode::Ask` returned something for every unrelated question of LongMemEval, for most of
  LoCoMo, and for every unanswerable one. With vectors it always does. An agent has to judge what it gets, or set
  `Query::min_confidence`.
- **Injecting is quiet.** It misses most of what asking finds.
- **Common words are slow in large stores.** With a million passages the slowest twentieth of the short queries takes
  about five times the median.

## What these numbers are not

- **Not question-answering accuracy.** No model reads the hits and no judge grades an answer. Finding the evidence is
  necessary for a correct answer, not sufficient. `comparison.md` has answers.
- **Not comparable with numbers other projects publish.** Most of those are answer accuracy, which depends on the
  answering model, the judge and the prompt. Where recall is published, the unit (session or turn), the definition
  (any, all or share), the turns that are indexed and the version of the dataset differ. Only systems that ran in the
  same harness can be compared: the baseline here and those in `comparison.md`.
- **Not a statement about other data.** Both benchmarks are English chats, largely written by models. The fixtures are
  small and invented.
- **Narrower than the intervals suggest on LoCoMo.** Its questions come from ten conversations, and the bootstrap
  treats them as independent.
- **Not a full measure of long turns.** A turn counts as found with any of its pieces, which need not be the one with
  the answer.

## Version 0.2

Measured on 2026-12-25, before and after the changes for version 0.2, on the development halves and never on the test
halves. The tables below this section are those of version 0.1.0 and stay as they are. The files are in
`bench/results/2026-12-25-version-0.2`.

**English did not change when somebody asks.** Every number of `Mode::Ask` is the same to three decimals, by words, with
the graph and with the vectors of all three models. `Mode::Inject` brings up more, because a short passage needs less:

| | some evidence injected | unrelated questions left alone |
|---|---:|---:|
| LongMemEval | 0.367 → 0.456 | 0.983 → 0.962 |
| LoCoMo | 0.243 → 0.333 | 1.000 → 0.994 |

**German, Spanish and French**, by words, on invented notes in `tests/fixtures/multilingual` with 70, 20 and 20
questions and 30, 10 and 10 that have no answer. Settings were chosen on half of the German questions; the numbers are
over all.

| | first hit | among 5 | injected | injected for nothing |
|---|---:|---:|---:|---:|
| German | 0.671 → 0.771 | 0.771 → 0.843 | 0.086 → 0.257 | 0 → 0 |
| German, with hints written from the passages alone | 0.929 | 0.986 | 0.743 | 0 |
| Spanish | 0.900 → 0.900 | 0.950 → 0.950 | 0.150 → 0.600 | 0 → 0 |
| French | 0.850 → 0.850 | 0.900 → 0.900 | 0.150 → 0.500 | 0 → 0 |

These corpora are small and were written for this library. They say which way something goes, not how far. In a large
store more questions about something else will bring something up.

**Speed**, words only, p50 / p95 / p99 in milliseconds, on the generated text described above:

| passages | | short query | long query | five common words |
|---:|---|---:|---:|---:|
| 5,000 | 0.1.0 | 0.41 / 1.77 / 4.62 | 2.10 / 3.96 / 4.74 | 1.23 / 1.99 / 2.19 |
| | 0.2 | 0.33 / 0.79 / 4.61 | 1.10 / 1.51 / 1.75 | 0.59 / 0.76 / 0.82 |
| 100,000 | 0.1.0 | 3.93 / 25.96 / 70.02 | 28.89 / 59.44 / 67.15 | 24.02 / 39.85 / 43.51 |
| | 0.2 | 1.50 / 6.70 / 42.87 | 7.00 / 11.83 / 12.95 | 4.11 / 6.53 / 7.64 |
| 1,000,000 | 0.1.0 | 35.71 / 170.08 / 333.23 | 205.39 / 257.69 / 272.37 | 177.45 / 215.61 / 217.98 |
| | 0.2 | 11.90 / 59.42 / 304.24 | 54.75 / 82.28 / 89.76 | 33.07 / 45.52 / 48.76 |

With a million passages and vectors a short question takes 25.3 / 72.7 ms (p50 / p95) and 218 / 247 with the reranker
behind it, without embedding the question.

Storing takes about as long as before, 11,764 instead of 10,085 passages per second with a million of them, and the file
has 1,209 instead of 1,204 MiB. A connection keeps up to 8 MiB of the file in memory instead of 2. Measured once with an
earlier state and not recorded: the peak memory of a process that searches 100,000 turns by words fell from 88 to 48
MiB, with a million from 746 to 555 MiB.

**Speed in German.** A store with a language that writes compounds as one word does more, because a word also finds the
compounds it is a part of. `memoryd-bench german` measures it with turns of about 45 words, p50 / p95 / p99 in
milliseconds. The same text in a store with English alone shows what that costs.

The ordinary case is prose: about 3,000 words of invented German, repeated with other names, numbers and compounds. The
nouns that are asked for are often only parts of compounds there, which version 0.1.0 did not find: its first column is
so fast because there is nothing to rank.

| passages | store | a common noun | a noun | three nouns | eight nouns | storing, s | file, MiB |
|---:|---|---:|---:|---:|---:|---:|---:|
| 5,000 | 0.1.0, German | 0.03 / 0.72 / 0.74 | 0.48 / 0.71 / 0.76 | 0.72 / 0.91 / 0.97 | 0.80 / 1.34 / 1.48 | 0.2 | 9 |
|  | 0.2, German | 0.60 / 0.73 / 0.77 | 0.59 / 0.72 / 0.75 | 0.92 / 1.05 / 1.08 | 1.34 / 1.69 / 1.80 | 0.4 | 8 |
|  | 0.2, English | 0.02 / 0.59 / 0.61 | 0.41 / 0.58 / 0.61 | 0.60 / 0.69 / 0.72 | 0.44 / 0.84 / 0.89 | 0.2 | 8 |
| 100,000 | 0.1.0, German | 0.05 / 3.89 / 4.86 | 2.39 / 5.05 / 6.09 | 4.24 / 9.24 / 10.77 | 11.41 / 18.33 / 21.97 | 5.6 | 73 |
|  | 0.2, German | 1.51 / 2.74 / 4.23 | 1.56 / 3.14 / 3.35 | 3.73 / 5.76 / 6.50 | 6.68 / 9.30 / 10.86 | 8.7 | 81 |
|  | 0.2, English | 0.02 / 1.81 / 2.06 | 1.06 / 1.74 / 2.14 | 1.49 / 3.16 / 3.64 | 2.73 / 4.87 / 5.55 | 4.4 | 73 |
| 1,000,000 | 0.1.0, German | 0.10 / 37.02 / 50.01 | 21.28 / 49.90 / 61.94 | 42.88 / 99.21 / 117.38 | 125.92 / 195.85 / 205.15 | 58.5 | 666 |
|  | 0.2, German | 11.51 / 21.18 / 37.56 | 11.65 / 25.51 / 27.71 | 14.15 / 34.21 / 38.60 | 33.73 / 52.60 / 63.74 | 90.6 | 737 |
|  | 0.2, English | 0.09 / 16.34 / 19.82 | 8.49 / 15.96 / 20.42 | 11.81 / 33.08 / 38.64 | 29.02 / 61.28 / 68.91 | 50.1 | 674 |

The worst case has a compound in every fourth place, made of 3,000 invented nouns, so that a common noun is a part of
hundreds of different ones:

| passages | store | a common noun | a noun | three nouns | eight nouns | storing, s | file, MiB |
|---:|---|---:|---:|---:|---:|---:|---:|
| 5,000 | 0.1.0, German | 0.70 / 0.76 / 0.83 | 0.31 / 0.70 / 0.73 | 0.81 / 0.94 / 0.98 | 1.11 / 1.42 / 1.52 | 0.3 | 9 |
|  | 0.2, German | 0.78 / 0.87 / 0.92 | 0.44 / 0.78 / 0.82 | 0.98 / 1.19 / 1.27 | 1.58 / 2.06 / 2.26 | 0.5 | 12 |
|  | 0.2, English | 0.58 / 0.65 / 0.68 | 0.27 / 0.64 / 0.69 | 0.67 / 0.80 / 0.84 | 0.70 / 0.99 / 1.07 | 0.2 | 9 |
| 100,000 | 0.1.0, German | 4.04 / 4.30 / 4.47 | 1.78 / 3.69 / 3.98 | 4.59 / 7.64 / 8.33 | 11.12 / 15.91 / 17.02 | 5.9 | 86 |
|  | 0.2, German | 3.41 / 3.56 / 3.66 | 1.83 / 3.37 / 3.44 | 4.43 / 6.35 / 8.54 | 9.74 / 13.52 / 15.02 | 13.3 | 124 |
|  | 0.2, English | 1.62 / 1.72 / 1.75 | 0.94 / 1.57 / 1.65 | 1.71 / 2.53 / 2.85 | 2.76 / 3.65 / 4.02 | 4.7 | 85 |
| 1,000,000 | 0.1.0, German | 38.89 / 39.60 / 40.43 | 12.66 / 34.63 / 37.91 | 43.27 / 77.17 / 86.08 | 113.64 / 170.12 / 183.16 | 63.9 | 777 |
|  | 0.2, German | 15.71 / 26.14 / 26.36 | 8.64 / 14.78 / 15.86 | 13.47 / 20.03 / 25.52 | 31.56 / 43.67 / 49.77 | 148.7 | 1128 |
|  | 0.2, English | 13.35 / 13.85 / 14.06 | 5.31 / 12.52 / 13.22 | 8.24 / 12.94 / 14.02 | 17.70 / 27.62 / 30.06 | 54.9 | 765 |

With 100,000 passages the medians are below those of version 0.1.0, except for one noun in the worst case, which takes
3% longer, and for the nouns that version did not find. With a million they are a half to a quarter of them. In a store
of 5,000 passages a search takes up to half a millisecond longer. Storing takes longer: 1.5 times as long as in version
0.1.0 with a million passages of prose and 2.3 times in the worst case. The file is 11% larger with prose and 45% in the
worst case. A store without such a language has neither cost.

**The language of every passage.** Version 0.2.2 tells it by itself. The same prose, written once in English and once in
German, and turn by turn in German, English and Spanish, p50 / p95 / p99 in milliseconds, compared with version 0.2.1 as
it was told or, for the mixture, as it was by default:

| passages | text | store | a noun | three nouns | eight nouns | storing, s | file, MiB |
|---:|---|---|---:|---:|---:|---:|---:|
| 5,000 | English | 0.2.1, as English | 0.67 / 0.88 / 0.90 | 1.02 / 1.24 / 1.30 | 1.48 / 1.74 / 1.85 | 0.1 | 7 |
|  |  | 0.2.2, automatic | 0.67 / 0.87 / 0.90 | 1.00 / 1.26 / 1.30 | 1.47 / 1.73 / 1.81 | 0.2 | 7 |
| 5,000 | German | 0.2.1, as German | 0.58 / 0.72 / 0.76 | 0.91 / 1.06 / 1.08 | 1.33 / 1.67 / 1.79 | 0.4 | 8 |
|  |  | 0.2.2, automatic | 0.59 / 0.73 / 0.77 | 0.93 / 1.07 / 1.14 | 1.37 / 1.73 / 1.83 | 0.4 | 10 |
| 5,000 | German, English, Spanish | 0.2.1, as English | 0.21 / 0.59 / 0.64 | 0.64 / 0.78 / 0.82 | 0.59 / 0.99 / 1.07 | 0.2 | 8 |
|  |  | 0.2.2, automatic | 0.42 / 0.66 / 0.71 | 0.90 / 1.00 / 1.04 | 1.30 / 1.65 / 1.70 | 0.3 | 7 |
| 100,000 | English | 0.2.1, as English | 4.40 / 8.25 / 8.52 | 9.60 / 14.86 / 20.07 | 17.16 / 22.56 / 24.99 | 3.5 | 65 |
|  |  | 0.2.2, automatic | 4.45 / 8.51 / 8.63 | 9.83 / 14.96 / 20.31 | 17.17 / 22.53 / 25.15 | 3.8 | 65 |
| 100,000 | German | 0.2.1, as German | 1.55 / 3.16 / 3.57 | 3.72 / 5.86 / 6.51 | 6.91 / 9.63 / 11.14 | 8.6 | 81 |
|  |  | 0.2.2, automatic | 1.56 / 3.17 / 3.46 | 3.79 / 5.85 / 6.61 | 7.02 / 9.79 / 11.24 | 9.5 | 83 |
| 100,000 | German, English, Spanish | 0.2.1, as English | 0.84 / 2.07 / 3.25 | 1.49 / 4.18 / 5.23 | 2.57 / 5.56 / 6.82 | 4.1 | 66 |
|  |  | 0.2.2, automatic | 1.35 / 2.21 / 3.31 | 2.56 / 4.98 / 6.06 | 4.95 / 7.39 / 8.73 | 6.7 | 70 |

A store in English searches as fast as before, and its file has one page of 4 KiB more. Storing takes 5 to 15% longer,
three to five microseconds for each passage, for reading its words once more. German text costs what it did when the
store was told, and 10% more to store. In a mixture a search takes longer than in a store that took everything for
English, because every word is looked up in three languages and compounds are found.

What is found, on the development halves by words: nothing changes on LoCoMo, and with the default channels nothing on
LongMemEval, question by question. With the lexical channel alone one question of LongMemEval has its evidence earlier.
The questions in German, Spanish and French have the same numbers in a store that is told nothing as in one that is told
its language: first / among five / injected 0.771 / 0.843 / 0.257, 0.900 / 0.950 / 0.600 and 0.850 / 0.900 / 0.500. By
default, as English, version 0.2.1 had 0.600 / 0.757 / 0.114, 0.850 / 0.950 / 0.350 and 0.750 / 1.000 / 0.200 (measured
once, not recorded). Its last 1.000 is among 16 notes and comes from words such as `de` and `la`, which it did not know
as stop words. The results are in `bench/results/2026-12-25-version-0.2.2`.

**Typeahead**, 20 hits, and what its index costs. The last two columns are the seconds to store the same text without
the index and with it:

| passages | start of a word | a word and the start of another | built in, s | adds, MiB | larger by | storing in batches, s | storing turns, s |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 5,000 | 0.25 / 0.31 / 0.33 | 0.30 / 0.56 / 0.66 | 0.1 | 2 | 20% | 0.2 → 0.7 | 0.4 → 0.9 |
| 100,000 | 0.44 / 0.53 / 0.61 | 1.05 / 3.14 / 3.86 | 2.8 | 34 | 27% | 4.5 → 15.5 | 8.5 → 21.4 |
| 1,000,000 | 0.49 / 0.61 / 0.70 | 2.46 / 23.00 / 32.06 | 33.9 | 321 | 27% | 51.0 → 167.3 | 97.1 → 231.8 |

Together with the German texts above the index makes the file up to a third larger, 10 to 32%, and storing takes 1.5 to
3.5 times as long, 1.42 to 3.62. A single letter in front of two other words has to be a word, and then costs 1.0 / 30.2
ms (p50 / p95) with a million passages, as much as the other two.

**Metadata on hits**, measured once and not recorded, adds 0.006 ms to a query in a store of 5,000 turns and 0.03 ms
with 100,000, for 13 hits each. It adds itself to the result: with an object of three small fields for each source and
each turn, a hit has 766 instead of 613 bytes of JSON. So switch it on where it is used, and mind its size where a
result goes to a model.

Several stores searched as one, and the local models, are compared in
[decisions.md](decisions.md#several-stores-are-ranked-apart-and-merged-by-their-best-passage). The commands:

```console
$ cargo run --release -p memoryd-bench --features dense -- run --dense --half development
$ cargo run --release -p memoryd-bench -- languages
$ cargo run --release -p memoryd-bench --features models -- mixed --model compact --model multilingual --model static
$ cargo run --release -p memoryd-bench -- federation --half development
$ cargo run --release -p memoryd-bench --features dense -- federation --dense --half development
$ cargo run --release -p memoryd-bench --features models -- models compact
$ cargo run --release -p memoryd-bench --features dense -- speed --rerank --passages 5000,100000,1000000
$ cargo run --release -p memoryd-bench -- german
$ cargo run --release -p memoryd-models --example memory_released -- <folder with the models> compact 50
```

## Results

`current` are the defaults of the library, `fixed` has no settings. In the tables of gates, `foreign` are questions
about other histories, and for the fixtures their own questions without an answer.

Speed is measured on invented words whose frequencies follow Zipf's law, in documents of ten paragraphs of 110 words.
Short queries have 3 words and long ones 20, drawn like the text, 200 of each. The vectors are random and have 384
dimensions, so the time to embed a question is not included. The table of the embedding models has it: 15.3 ms for
bge-small, on one thread of the CPU. Its number of threads is for passages, of which it embeds several at once. The
reranker reads the first 50 passages. The baseline joins all words by `OR`, so it reads the lists of common words, which
memoryd drops. Nothing else was running.

<!-- results: begin -->

### Configuration

- Commit: `9d43729aa7`, sources `e7ecb04d93ad7f83`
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
    "length_penalty": 1.0,
    "length_prior": 20.0,
    "common_term_share": 0.25,
    "common_matches": 2000,
    "max_query_terms": 12,
    "max_matches": 200000,
    "min_prefix_chars": 6,
    "prefix_weight": 0.5,
    "min_collection": 1000,
    "evidence_terms": 6,
    "ask_gate": 0.15,
    "inject_gate": 0.75,
    "inject_min_terms": 1,
    "ask_similarity": null,
    "inject_similarity": null,
    "candidates": 100,
    "candidates_per_source": 10,
    "other_speakers": 0.6,
    "graph_edges": 8
  },
  "per_source": 8,
  "rrf_k": null,
  "weights": {
    "lexical": 1.0,
    "dense": 1.0,
    "graph": 0.5,
    "recency": 0.05,
    "dates": 0.3,
    "neighbours": 0.5
  }
}
```

</details>

Embedding models, on passages of at most 900 characters.

| model | threads | passages/s | question, ms |
|---|---:|---:|---:|
| minishlab/potion-retrieval-32M | 30 | 718369 | 0.001 |
| Snowflake/snowflake-arctic-embed-xs | 20 | 404 | 8.140 |
| BAAI/bge-small-en-v1.5 | 20 | 213 | 15.302 |

### Overview, test half

LongMemEval-S (cleaned)

| arm | settings | questions | sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters |
|---|---|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.880 | 0.813 | 0.681 | 0.767 |
| lexical + recency | current | 233 | 0.880 | 0.816 | 0.682 | 0.772 |
| words (default without vectors) | current | 233 | 0.871 | 0.826 | 0.686 | 0.807 |
| words + static | current | 233 | 0.918 | 0.846 | 0.702 | 0.846 |
| static only | current | 233 | 0.910 | 0.810 | 0.631 | 0.772 |
| words + arctic-embed-xs | current | 233 | 0.936 | 0.847 | 0.697 | 0.832 |
| arctic-embed-xs only | current | 233 | 0.888 | 0.713 | 0.524 | 0.662 |
| words + bge-small | current | 233 | 0.940 | 0.866 | 0.707 | 0.858 |
| bge-small only | current | 233 | 0.927 | 0.793 | 0.580 | 0.755 |
| words + bge-small, order only | current | 233 | 0.914 | 0.845 | 0.698 | 0.832 |
| words + bge-small, RRF | current | 233 | 0.927 | 0.888 | 0.694 | 0.861 |
| FTS5 baseline | fixed | 233 | 0.828 | 0.770 | 0.641 | 0.666 |

LoCoMo

| arm | settings | questions | sessions all@5 | turns share@10 | turns nDCG@10 | share in 4000 characters |
|---|---|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.768 | 0.652 | 0.522 | 0.718 |
| lexical + recency | current | 762 | 0.771 | 0.647 | 0.520 | 0.718 |
| words (default without vectors) | current | 762 | 0.786 | 0.692 | 0.559 | 0.775 |
| words + graph | current | 762 | 0.793 | 0.691 | 0.559 | 0.775 |
| words + static | current | 762 | 0.763 | 0.668 | 0.516 | 0.789 |
| static only | current | 762 | 0.513 | 0.357 | 0.247 | 0.609 |
| words + arctic-embed-xs | current | 762 | 0.786 | 0.727 | 0.572 | 0.824 |
| arctic-embed-xs only | current | 762 | 0.700 | 0.606 | 0.454 | 0.715 |
| words + bge-small | current | 762 | 0.808 | 0.763 | 0.596 | 0.853 |
| bge-small only | current | 762 | 0.688 | 0.587 | 0.424 | 0.746 |
| words + bge-small, order only | current | 762 | 0.793 | 0.699 | 0.570 | 0.736 |
| words + bge-small, RRF | current | 762 | 0.804 | 0.752 | 0.579 | 0.853 |
| FTS5 baseline | fixed | 762 | 0.686 | 0.486 | 0.357 | 0.486 |

### LongMemEval-S (cleaned)

500 histories, 23867 sessions, 246750 turns; 0 evidence labels name no turn.

#### sessions, test half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.931 | 0.979 | 0.305 | 0.828 | 0.880 | 0.923 | 0.943 | 0.948 | 0.931 |
| lexical + recency | current | 233 | 0.931 | 0.979 | 0.305 | 0.828 | 0.880 | 0.923 | 0.941 | 0.948 | 0.932 |
| words (default without vectors) | current | 233 | 0.914 | 0.974 | 0.300 | 0.828 | 0.871 | 0.927 | 0.934 | 0.942 | 0.930 |
| words + static | current | 233 | 0.940 | 0.983 | 0.318 | 0.845 | 0.918 | 0.970 | 0.958 | 0.962 | 0.959 |
| static only | current | 233 | 0.897 | 0.983 | 0.292 | 0.828 | 0.910 | 0.970 | 0.956 | 0.938 | 0.938 |
| words + arctic-embed-xs | current | 233 | 0.927 | 0.991 | 0.305 | 0.858 | 0.936 | 0.961 | 0.970 | 0.957 | 0.952 |
| arctic-embed-xs only | current | 233 | 0.888 | 0.983 | 0.305 | 0.811 | 0.888 | 0.961 | 0.945 | 0.932 | 0.932 |
| words + bge-small | current | 233 | 0.931 | 0.996 | 0.305 | 0.867 | 0.940 | 0.974 | 0.976 | 0.961 | 0.958 |
| bge-small only | current | 233 | 0.897 | 0.996 | 0.288 | 0.820 | 0.927 | 0.979 | 0.972 | 0.936 | 0.938 |
| words + bge-small, order only | current | 233 | 0.931 | 0.991 | 0.305 | 0.858 | 0.914 | 0.944 | 0.965 | 0.959 | 0.950 |
| words + bge-small, RRF | current | 233 | 0.918 | 0.991 | 0.300 | 0.858 | 0.927 | 0.966 | 0.968 | 0.954 | 0.953 |
| FTS5 baseline | fixed | 233 | 0.893 | 0.957 | 0.296 | 0.781 | 0.828 | 0.910 | 0.902 | 0.923 | 0.909 |

#### turns, test half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.584 | 0.854 | 0.601 | 0.725 | 0.367 | 0.621 | 0.721 | 0.813 | 0.697 | 0.681 |
| lexical + recency | current | 233 | 0.584 | 0.854 | 0.601 | 0.730 | 0.367 | 0.626 | 0.721 | 0.816 | 0.696 | 0.682 |
| words (default without vectors) | current | 233 | 0.575 | 0.863 | 0.605 | 0.734 | 0.348 | 0.644 | 0.729 | 0.826 | 0.705 | 0.686 |
| words + static | current | 233 | 0.584 | 0.893 | 0.631 | 0.751 | 0.350 | 0.659 | 0.761 | 0.846 | 0.720 | 0.702 |
| static only | current | 233 | 0.489 | 0.858 | 0.554 | 0.695 | 0.297 | 0.556 | 0.704 | 0.810 | 0.641 | 0.631 |
| words + arctic-embed-xs | current | 233 | 0.579 | 0.884 | 0.622 | 0.760 | 0.350 | 0.657 | 0.751 | 0.847 | 0.718 | 0.697 |
| arctic-embed-xs only | current | 233 | 0.348 | 0.760 | 0.416 | 0.584 | 0.231 | 0.454 | 0.581 | 0.713 | 0.521 | 0.524 |
| words + bge-small | current | 233 | 0.562 | 0.918 | 0.631 | 0.773 | 0.345 | 0.652 | 0.772 | 0.866 | 0.720 | 0.707 |
| bge-small only | current | 233 | 0.373 | 0.811 | 0.476 | 0.691 | 0.242 | 0.496 | 0.635 | 0.793 | 0.559 | 0.580 |
| words + bge-small, order only | current | 233 | 0.558 | 0.906 | 0.627 | 0.755 | 0.344 | 0.648 | 0.765 | 0.845 | 0.712 | 0.698 |
| words + bge-small, RRF | current | 233 | 0.519 | 0.893 | 0.627 | 0.807 | 0.317 | 0.637 | 0.755 | 0.888 | 0.687 | 0.694 |
| FTS5 baseline | fixed | 233 | 0.541 | 0.777 | 0.567 | 0.682 | 0.354 | 0.582 | 0.669 | 0.770 | 0.658 | 0.641 |

#### delivered, test half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 233 | 0.871 | 0.767 | 3933 | 0.000 | 0.000 | 0.373 | 583 | 0.549 | 0.983 |
| lexical + recency | current | 233 | 0.876 | 0.772 | 3932 | 0.000 | 0.000 | 0.373 | 583 | 0.549 | 0.983 |
| words (default without vectors) | current | 233 | 0.906 | 0.807 | 3937 | 0.000 | 0.000 | 0.378 | 584 | 0.549 | 0.983 |
| words + static | current | 233 | 0.936 | 0.846 | 3948 | 0.000 | 0.000 | 0.378 | 585 | 0.549 | 0.983 |
| static only | current | 233 | 0.888 | 0.772 | 3941 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + arctic-embed-xs | current | 233 | 0.927 | 0.832 | 3938 | 0.000 | 0.000 | 0.378 | 585 | 0.549 | 0.983 |
| arctic-embed-xs only | current | 233 | 0.820 | 0.662 | 3943 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small | current | 233 | 0.948 | 0.858 | 3949 | 0.000 | 0.000 | 0.378 | 584 | 0.549 | 0.983 |
| bge-small only | current | 233 | 0.876 | 0.755 | 3943 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small, order only | current | 233 | 0.923 | 0.832 | 3937 | 0.000 | 0.000 | 0.378 | 584 | 0.549 | 0.983 |
| words + bge-small, RRF | current | 233 | 0.944 | 0.861 | 3942 | 0.000 | 0.000 | 0.373 | 586 | 0.549 | 0.983 |
| FTS5 baseline | fixed | 233 | 0.777 | 0.666 | 3982 | 0.000 | - | - | - | - | - |

#### by question type, test half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | knowledge-update | 40 | 0.975 | 0.988 | 0.817 | 0.912 | 0.750 | 0.863 | 0.000 |
| lexical | multi-session | 61 | 0.754 | 0.954 | 0.553 | 0.709 | 0.573 | 0.640 | 0.000 |
| lexical | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.875 | 0.734 | 0.833 | 0.000 |
| lexical | single-session-preference | 19 | 0.895 | 0.895 | 0.447 | 0.553 | 0.423 | 0.482 | 0.000 |
| lexical | single-session-user | 30 | 1.000 | 1.000 | 0.967 | 0.967 | 0.864 | 0.933 | 0.000 |
| lexical | temporal-reasoning | 59 | 0.831 | 0.933 | 0.747 | 0.835 | 0.715 | 0.815 | 0.000 |
| lexical | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency | knowledge-update | 40 | 0.975 | 0.988 | 0.829 | 0.912 | 0.749 | 0.863 | 0.000 |
| lexical + recency | multi-session | 61 | 0.754 | 0.954 | 0.545 | 0.717 | 0.574 | 0.640 | 0.000 |
| lexical + recency | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.875 | 0.735 | 0.875 | 0.000 |
| lexical + recency | single-session-preference | 19 | 0.895 | 0.895 | 0.447 | 0.553 | 0.422 | 0.482 | 0.000 |
| lexical + recency | single-session-user | 30 | 1.000 | 1.000 | 0.967 | 0.967 | 0.866 | 0.933 | 0.000 |
| lexical + recency | temporal-reasoning | 59 | 0.831 | 0.942 | 0.747 | 0.835 | 0.716 | 0.815 | 0.000 |
| lexical + recency | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words (default without vectors) | knowledge-update | 40 | 0.950 | 0.988 | 0.875 | 0.912 | 0.758 | 0.912 | 0.000 |
| words (default without vectors) | multi-session | 61 | 0.754 | 0.957 | 0.556 | 0.715 | 0.599 | 0.681 | 0.000 |
| words (default without vectors) | single-session-assistant | 24 | 1.000 | 1.000 | 0.750 | 0.917 | 0.648 | 0.875 | 0.000 |
| words (default without vectors) | single-session-preference | 19 | 0.895 | 0.895 | 0.465 | 0.649 | 0.481 | 0.596 | 0.000 |
| words (default without vectors) | single-session-user | 30 | 1.000 | 1.000 | 0.967 | 0.967 | 0.864 | 0.967 | 0.000 |
| words (default without vectors) | temporal-reasoning | 59 | 0.814 | 0.942 | 0.767 | 0.829 | 0.717 | 0.827 | 0.000 |
| words (default without vectors) | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + static | knowledge-update | 40 | 1.000 | 1.000 | 0.879 | 0.938 | 0.750 | 0.925 | 0.000 |
| words + static | multi-session | 61 | 0.885 | 0.984 | 0.629 | 0.773 | 0.654 | 0.752 | 0.000 |
| words + static | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.917 | 0.632 | 0.917 | 0.000 |
| words + static | single-session-preference | 19 | 0.947 | 1.000 | 0.544 | 0.719 | 0.550 | 0.719 | 0.000 |
| words + static | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.860 | 0.967 | 0.000 |
| words + static | temporal-reasoning | 59 | 0.814 | 0.966 | 0.769 | 0.812 | 0.715 | 0.840 | 0.000 |
| words + static | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| static only | knowledge-update | 40 | 0.950 | 0.988 | 0.792 | 0.875 | 0.657 | 0.887 | 0.000 |
| static only | multi-session | 61 | 0.869 | 0.984 | 0.620 | 0.754 | 0.600 | 0.689 | 0.000 |
| static only | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.833 | 0.626 | 0.833 | 0.000 |
| static only | single-session-preference | 19 | 0.947 | 1.000 | 0.491 | 0.675 | 0.421 | 0.649 | 0.000 |
| static only | single-session-user | 30 | 1.000 | 1.000 | 0.833 | 0.933 | 0.761 | 0.900 | 0.000 |
| static only | temporal-reasoning | 59 | 0.831 | 0.974 | 0.682 | 0.795 | 0.650 | 0.730 | 0.000 |
| static only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + arctic-embed-xs | knowledge-update | 40 | 0.975 | 0.988 | 0.879 | 0.963 | 0.765 | 0.938 | 0.000 |
| words + arctic-embed-xs | multi-session | 61 | 0.918 | 0.980 | 0.598 | 0.734 | 0.640 | 0.699 | 0.000 |
| words + arctic-embed-xs | single-session-assistant | 24 | 1.000 | 1.000 | 0.875 | 1.000 | 0.697 | 1.000 | 0.000 |
| words + arctic-embed-xs | single-session-preference | 19 | 1.000 | 1.000 | 0.675 | 0.728 | 0.569 | 0.728 | 0.000 |
| words + arctic-embed-xs | single-session-user | 30 | 1.000 | 1.000 | 0.950 | 0.950 | 0.855 | 0.967 | 0.000 |
| words + arctic-embed-xs | temporal-reasoning | 59 | 0.847 | 0.968 | 0.694 | 0.810 | 0.672 | 0.793 | 0.000 |
| words + arctic-embed-xs | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| arctic-embed-xs only | knowledge-update | 40 | 0.975 | 1.000 | 0.613 | 0.879 | 0.552 | 0.729 | 0.000 |
| arctic-embed-xs only | multi-session | 61 | 0.820 | 0.980 | 0.496 | 0.638 | 0.483 | 0.578 | 0.000 |
| arctic-embed-xs only | single-session-assistant | 24 | 1.000 | 1.000 | 0.875 | 0.958 | 0.777 | 0.958 | 0.000 |
| arctic-embed-xs only | single-session-preference | 19 | 1.000 | 1.000 | 0.500 | 0.632 | 0.396 | 0.632 | 0.000 |
| arctic-embed-xs only | single-session-user | 30 | 0.967 | 1.000 | 0.750 | 0.783 | 0.653 | 0.783 | 0.000 |
| arctic-embed-xs only | temporal-reasoning | 59 | 0.780 | 0.949 | 0.469 | 0.569 | 0.421 | 0.531 | 0.000 |
| arctic-embed-xs only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small | knowledge-update | 40 | 1.000 | 1.000 | 0.892 | 0.963 | 0.745 | 0.950 | 0.000 |
| words + bge-small | multi-session | 61 | 0.902 | 0.984 | 0.628 | 0.775 | 0.656 | 0.742 | 0.000 |
| words + bge-small | single-session-assistant | 24 | 1.000 | 1.000 | 0.875 | 0.958 | 0.678 | 0.958 | 0.000 |
| words + bge-small | single-session-preference | 19 | 1.000 | 1.000 | 0.623 | 0.798 | 0.616 | 0.798 | 0.000 |
| words + bge-small | single-session-user | 30 | 1.000 | 1.000 | 0.967 | 0.967 | 0.851 | 0.967 | 0.000 |
| words + bge-small | temporal-reasoning | 59 | 0.864 | 0.971 | 0.747 | 0.827 | 0.703 | 0.838 | 0.000 |
| words + bge-small | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| bge-small only | knowledge-update | 40 | 1.000 | 1.000 | 0.633 | 0.879 | 0.547 | 0.792 | 0.000 |
| bge-small only | multi-session | 61 | 0.852 | 0.984 | 0.575 | 0.768 | 0.556 | 0.691 | 0.000 |
| bge-small only | single-session-assistant | 24 | 1.000 | 1.000 | 0.875 | 0.917 | 0.736 | 0.917 | 0.000 |
| bge-small only | single-session-preference | 19 | 1.000 | 1.000 | 0.588 | 0.825 | 0.626 | 0.877 | 0.000 |
| bge-small only | single-session-user | 30 | 1.000 | 1.000 | 0.767 | 0.800 | 0.626 | 0.800 | 0.000 |
| bge-small only | temporal-reasoning | 59 | 0.864 | 0.972 | 0.549 | 0.698 | 0.526 | 0.670 | 0.000 |
| bge-small only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small, order only | knowledge-update | 40 | 0.975 | 0.988 | 0.879 | 0.938 | 0.734 | 0.925 | 0.000 |
| words + bge-small, order only | multi-session | 61 | 0.852 | 0.975 | 0.638 | 0.781 | 0.654 | 0.749 | 0.000 |
| words + bge-small, order only | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.875 | 0.637 | 0.875 | 0.000 |
| words + bge-small, order only | single-session-preference | 19 | 0.947 | 0.947 | 0.570 | 0.675 | 0.571 | 0.623 | 0.000 |
| words + bge-small, order only | single-session-user | 30 | 1.000 | 1.000 | 0.967 | 0.967 | 0.856 | 0.967 | 0.000 |
| words + bge-small, order only | temporal-reasoning | 59 | 0.847 | 0.953 | 0.750 | 0.829 | 0.703 | 0.835 | 0.000 |
| words + bge-small, order only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small, RRF | knowledge-update | 40 | 1.000 | 1.000 | 0.842 | 0.975 | 0.704 | 0.925 | 0.000 |
| words + bge-small, RRF | multi-session | 61 | 0.902 | 0.971 | 0.608 | 0.803 | 0.648 | 0.761 | 0.000 |
| words + bge-small, RRF | single-session-assistant | 24 | 1.000 | 1.000 | 0.833 | 0.958 | 0.688 | 0.958 | 0.000 |
| words + bge-small, RRF | single-session-preference | 19 | 0.947 | 1.000 | 0.667 | 0.877 | 0.651 | 0.825 | 0.000 |
| words + bge-small, RRF | single-session-user | 30 | 1.000 | 1.000 | 0.933 | 0.967 | 0.808 | 0.967 | 0.000 |
| words + bge-small, RRF | temporal-reasoning | 59 | 0.831 | 0.977 | 0.753 | 0.850 | 0.692 | 0.838 | 0.000 |
| words + bge-small, RRF | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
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
| lexical | current | 237 | 0.865 | 0.949 | 0.321 | 0.747 | 0.810 | 0.899 | 0.890 | 0.904 | 0.891 |
| lexical + recency | current | 237 | 0.869 | 0.954 | 0.321 | 0.743 | 0.814 | 0.903 | 0.894 | 0.907 | 0.893 |
| words (default without vectors) | current | 237 | 0.878 | 0.962 | 0.325 | 0.764 | 0.831 | 0.903 | 0.905 | 0.917 | 0.901 |
| words + static | current | 237 | 0.899 | 0.979 | 0.321 | 0.835 | 0.890 | 0.970 | 0.942 | 0.935 | 0.935 |
| static only | current | 237 | 0.869 | 0.979 | 0.316 | 0.806 | 0.895 | 0.954 | 0.943 | 0.915 | 0.917 |
| words + arctic-embed-xs | current | 237 | 0.903 | 0.979 | 0.338 | 0.827 | 0.899 | 0.949 | 0.949 | 0.936 | 0.934 |
| arctic-embed-xs only | current | 237 | 0.865 | 0.966 | 0.321 | 0.789 | 0.861 | 0.937 | 0.927 | 0.912 | 0.910 |
| words + bge-small | current | 237 | 0.920 | 0.992 | 0.346 | 0.840 | 0.920 | 0.966 | 0.961 | 0.946 | 0.944 |
| bge-small only | current | 237 | 0.899 | 0.979 | 0.325 | 0.814 | 0.911 | 0.958 | 0.952 | 0.938 | 0.931 |
| words + bge-small, order only | current | 237 | 0.920 | 0.979 | 0.346 | 0.823 | 0.886 | 0.937 | 0.940 | 0.946 | 0.935 |
| words + bge-small, RRF | current | 237 | 0.907 | 0.983 | 0.333 | 0.840 | 0.903 | 0.962 | 0.950 | 0.940 | 0.937 |
| FTS5 baseline | fixed | 237 | 0.823 | 0.945 | 0.316 | 0.726 | 0.772 | 0.865 | 0.864 | 0.872 | 0.858 |

#### turns, development half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 237 | 0.561 | 0.823 | 0.608 | 0.743 | 0.382 | 0.640 | 0.713 | 0.820 | 0.681 | 0.677 |
| lexical + recency | current | 237 | 0.561 | 0.823 | 0.599 | 0.743 | 0.382 | 0.642 | 0.710 | 0.819 | 0.681 | 0.677 |
| words (default without vectors) | current | 237 | 0.591 | 0.852 | 0.637 | 0.764 | 0.400 | 0.670 | 0.742 | 0.832 | 0.708 | 0.700 |
| words + static | current | 237 | 0.612 | 0.873 | 0.654 | 0.776 | 0.401 | 0.675 | 0.763 | 0.849 | 0.723 | 0.717 |
| static only | current | 237 | 0.481 | 0.823 | 0.565 | 0.717 | 0.309 | 0.566 | 0.685 | 0.804 | 0.621 | 0.627 |
| words + arctic-embed-xs | current | 237 | 0.578 | 0.861 | 0.633 | 0.759 | 0.386 | 0.650 | 0.747 | 0.837 | 0.705 | 0.695 |
| arctic-embed-xs only | current | 237 | 0.283 | 0.730 | 0.426 | 0.599 | 0.208 | 0.472 | 0.564 | 0.707 | 0.479 | 0.500 |
| words + bge-small | current | 237 | 0.603 | 0.869 | 0.671 | 0.806 | 0.400 | 0.676 | 0.772 | 0.875 | 0.725 | 0.725 |
| bge-small only | current | 237 | 0.384 | 0.819 | 0.506 | 0.696 | 0.259 | 0.525 | 0.660 | 0.797 | 0.566 | 0.585 |
| words + bge-small, order only | current | 237 | 0.603 | 0.869 | 0.650 | 0.785 | 0.400 | 0.671 | 0.761 | 0.855 | 0.722 | 0.717 |
| words + bge-small, RRF | current | 237 | 0.536 | 0.882 | 0.658 | 0.810 | 0.356 | 0.654 | 0.768 | 0.877 | 0.687 | 0.700 |
| FTS5 baseline | fixed | 237 | 0.549 | 0.797 | 0.565 | 0.696 | 0.382 | 0.596 | 0.677 | 0.772 | 0.662 | 0.645 |

#### delivered, development half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 237 | 0.848 | 0.768 | 3940 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| lexical + recency | current | 237 | 0.852 | 0.772 | 3939 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| words (default without vectors) | current | 237 | 0.886 | 0.809 | 3945 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| words + static | current | 237 | 0.907 | 0.837 | 3936 | 0.000 | 0.000 | 0.367 | 565 | 0.532 | 0.983 |
| static only | current | 237 | 0.865 | 0.758 | 3949 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + arctic-embed-xs | current | 237 | 0.895 | 0.805 | 3939 | 0.000 | 0.000 | 0.367 | 565 | 0.532 | 0.983 |
| arctic-embed-xs only | current | 237 | 0.776 | 0.642 | 3947 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small | current | 237 | 0.920 | 0.850 | 3949 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| bge-small only | current | 237 | 0.844 | 0.732 | 3944 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small, order only | current | 237 | 0.899 | 0.828 | 3944 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| words + bge-small, RRF | current | 237 | 0.924 | 0.853 | 3941 | 0.000 | 0.000 | 0.367 | 564 | 0.532 | 0.983 |
| FTS5 baseline | fixed | 237 | 0.789 | 0.676 | 3977 | 0.000 | - | - | - | - | - |

#### by question type, development half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | knowledge-update | 32 | 0.969 | 1.000 | 0.891 | 0.969 | 0.799 | 0.969 | 0.000 |
| lexical | multi-session | 60 | 0.650 | 0.905 | 0.573 | 0.713 | 0.578 | 0.637 | 0.000 |
| lexical | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.938 | 0.841 | 0.906 | 0.000 |
| lexical | single-session-preference | 11 | 0.545 | 0.909 | 0.409 | 0.500 | 0.353 | 0.500 | 0.000 |
| lexical | single-session-user | 34 | 0.971 | 1.000 | 0.853 | 0.941 | 0.776 | 0.912 | 0.000 |
| lexical | temporal-reasoning | 68 | 0.750 | 0.914 | 0.655 | 0.780 | 0.631 | 0.695 | 0.000 |
| lexical | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| lexical + recency | knowledge-update | 32 | 0.969 | 1.000 | 0.875 | 0.938 | 0.789 | 0.953 | 0.000 |
| lexical + recency | multi-session | 60 | 0.650 | 0.905 | 0.564 | 0.713 | 0.579 | 0.637 | 0.000 |
| lexical + recency | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.938 | 0.841 | 0.906 | 0.000 |
| lexical + recency | single-session-preference | 11 | 0.636 | 0.909 | 0.409 | 0.500 | 0.354 | 0.500 | 0.000 |
| lexical + recency | single-session-user | 34 | 0.971 | 1.000 | 0.853 | 0.941 | 0.776 | 0.912 | 0.000 |
| lexical + recency | temporal-reasoning | 68 | 0.750 | 0.921 | 0.661 | 0.792 | 0.637 | 0.717 | 0.000 |
| lexical + recency | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words (default without vectors) | knowledge-update | 32 | 0.969 | 1.000 | 0.906 | 0.969 | 0.809 | 0.969 | 0.000 |
| words (default without vectors) | multi-session | 60 | 0.650 | 0.909 | 0.581 | 0.712 | 0.602 | 0.686 | 0.000 |
| words (default without vectors) | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.938 | 0.776 | 0.906 | 0.000 |
| words (default without vectors) | single-session-preference | 11 | 0.727 | 0.909 | 0.409 | 0.591 | 0.427 | 0.591 | 0.000 |
| words (default without vectors) | single-session-user | 34 | 1.000 | 1.000 | 0.912 | 0.941 | 0.840 | 0.941 | 0.000 |
| words (default without vectors) | temporal-reasoning | 68 | 0.779 | 0.921 | 0.713 | 0.809 | 0.676 | 0.765 | 0.000 |
| words (default without vectors) | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + static | knowledge-update | 32 | 1.000 | 1.000 | 0.906 | 1.000 | 0.857 | 1.000 | 0.000 |
| words + static | multi-session | 60 | 0.817 | 0.975 | 0.665 | 0.783 | 0.665 | 0.777 | 0.000 |
| words + static | single-session-assistant | 32 | 1.000 | 1.000 | 0.844 | 0.875 | 0.697 | 0.875 | 0.000 |
| words + static | single-session-preference | 11 | 0.909 | 1.000 | 0.485 | 0.697 | 0.448 | 0.697 | 0.000 |
| words + static | single-session-user | 34 | 1.000 | 1.000 | 0.941 | 0.941 | 0.868 | 0.941 | 0.000 |
| words + static | temporal-reasoning | 68 | 0.794 | 0.966 | 0.700 | 0.803 | 0.674 | 0.767 | 0.000 |
| words + static | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| static only | knowledge-update | 32 | 1.000 | 1.000 | 0.812 | 0.922 | 0.765 | 0.859 | 0.000 |
| static only | multi-session | 60 | 0.833 | 0.975 | 0.620 | 0.781 | 0.602 | 0.740 | 0.000 |
| static only | single-session-assistant | 32 | 1.000 | 1.000 | 0.812 | 0.844 | 0.616 | 0.844 | 0.000 |
| static only | single-session-preference | 11 | 0.909 | 0.909 | 0.424 | 0.561 | 0.375 | 0.561 | 0.000 |
| static only | single-session-user | 34 | 1.000 | 1.000 | 0.824 | 0.882 | 0.717 | 0.853 | 0.000 |
| static only | temporal-reasoning | 68 | 0.794 | 0.929 | 0.594 | 0.751 | 0.586 | 0.670 | 0.000 |
| static only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + arctic-embed-xs | knowledge-update | 32 | 1.000 | 1.000 | 0.891 | 0.953 | 0.784 | 0.953 | 0.000 |
| words + arctic-embed-xs | multi-session | 60 | 0.817 | 0.968 | 0.619 | 0.734 | 0.619 | 0.689 | 0.000 |
| words + arctic-embed-xs | single-session-assistant | 32 | 1.000 | 1.000 | 0.875 | 0.938 | 0.755 | 0.938 | 0.000 |
| words + arctic-embed-xs | single-session-preference | 11 | 1.000 | 1.000 | 0.485 | 0.667 | 0.512 | 0.576 | 0.000 |
| words + arctic-embed-xs | single-session-user | 34 | 1.000 | 1.000 | 0.941 | 0.971 | 0.823 | 0.971 | 0.000 |
| words + arctic-embed-xs | temporal-reasoning | 68 | 0.809 | 0.942 | 0.677 | 0.786 | 0.656 | 0.729 | 0.000 |
| words + arctic-embed-xs | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| arctic-embed-xs only | knowledge-update | 32 | 0.969 | 1.000 | 0.609 | 0.891 | 0.567 | 0.750 | 0.000 |
| arctic-embed-xs only | multi-session | 60 | 0.783 | 0.969 | 0.389 | 0.580 | 0.392 | 0.504 | 0.000 |
| arctic-embed-xs only | single-session-assistant | 32 | 1.000 | 1.000 | 0.938 | 0.969 | 0.853 | 0.938 | 0.000 |
| arctic-embed-xs only | single-session-preference | 11 | 0.909 | 0.909 | 0.530 | 0.530 | 0.369 | 0.530 | 0.000 |
| arctic-embed-xs only | single-session-user | 34 | 0.971 | 0.971 | 0.794 | 0.882 | 0.583 | 0.882 | 0.000 |
| arctic-embed-xs only | temporal-reasoning | 68 | 0.750 | 0.928 | 0.412 | 0.550 | 0.378 | 0.471 | 0.000 |
| arctic-embed-xs only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small | knowledge-update | 32 | 1.000 | 1.000 | 0.859 | 0.953 | 0.802 | 0.938 | 0.000 |
| words + bge-small | multi-session | 60 | 0.850 | 0.976 | 0.657 | 0.772 | 0.653 | 0.723 | 0.000 |
| words + bge-small | single-session-assistant | 32 | 1.000 | 1.000 | 0.906 | 0.938 | 0.740 | 0.938 | 0.000 |
| words + bge-small | single-session-preference | 11 | 1.000 | 1.000 | 0.712 | 0.833 | 0.636 | 0.833 | 0.000 |
| words + bge-small | single-session-user | 34 | 1.000 | 1.000 | 0.912 | 0.971 | 0.859 | 0.971 | 0.000 |
| words + bge-small | temporal-reasoning | 68 | 0.853 | 0.955 | 0.709 | 0.857 | 0.692 | 0.823 | 0.000 |
| words + bge-small | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| bge-small only | knowledge-update | 32 | 1.000 | 1.000 | 0.656 | 0.844 | 0.563 | 0.766 | 0.000 |
| bge-small only | multi-session | 60 | 0.917 | 0.988 | 0.541 | 0.757 | 0.566 | 0.668 | 0.000 |
| bge-small only | single-session-assistant | 32 | 1.000 | 1.000 | 0.906 | 0.969 | 0.758 | 0.969 | 0.000 |
| bge-small only | single-session-preference | 11 | 0.909 | 0.909 | 0.697 | 0.742 | 0.618 | 0.697 | 0.000 |
| bge-small only | single-session-user | 34 | 0.971 | 0.971 | 0.853 | 0.912 | 0.659 | 0.882 | 0.000 |
| bge-small only | temporal-reasoning | 68 | 0.794 | 0.940 | 0.547 | 0.680 | 0.489 | 0.594 | 0.000 |
| bge-small only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small, order only | knowledge-update | 32 | 1.000 | 1.000 | 0.859 | 0.953 | 0.801 | 0.922 | 0.000 |
| words + bge-small, order only | multi-session | 60 | 0.800 | 0.947 | 0.634 | 0.773 | 0.652 | 0.725 | 0.000 |
| words + bge-small, order only | single-session-assistant | 32 | 1.000 | 1.000 | 0.906 | 0.938 | 0.741 | 0.938 | 0.000 |
| words + bge-small, order only | single-session-preference | 11 | 0.909 | 1.000 | 0.591 | 0.682 | 0.564 | 0.682 | 0.000 |
| words + bge-small, order only | single-session-user | 34 | 1.000 | 1.000 | 0.912 | 0.941 | 0.849 | 0.941 | 0.000 |
| words + bge-small, order only | temporal-reasoning | 68 | 0.794 | 0.928 | 0.712 | 0.825 | 0.681 | 0.791 | 0.000 |
| words + bge-small, order only | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
| words + bge-small, RRF | knowledge-update | 32 | 1.000 | 1.000 | 0.859 | 0.969 | 0.770 | 0.969 | 0.000 |
| words + bge-small, RRF | multi-session | 60 | 0.833 | 0.984 | 0.628 | 0.800 | 0.637 | 0.754 | 0.000 |
| words + bge-small, RRF | single-session-assistant | 32 | 1.000 | 1.000 | 0.906 | 0.938 | 0.732 | 0.938 | 0.000 |
| words + bge-small, RRF | single-session-preference | 11 | 1.000 | 1.000 | 0.712 | 0.742 | 0.606 | 0.742 | 0.000 |
| words + bge-small, RRF | single-session-user | 34 | 1.000 | 1.000 | 0.971 | 0.971 | 0.834 | 0.971 | 0.000 |
| words + bge-small, RRF | temporal-reasoning | 68 | 0.809 | 0.950 | 0.692 | 0.850 | 0.657 | 0.805 | 0.000 |
| words + bge-small, RRF | unanswerable | 15 | - | - | - | - | - | - | 0.000 |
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
| lexical, current | FTS5 baseline | session.all@5 | +0.052 | +0.021 to +0.086 |
| lexical, current | FTS5 baseline | turn.share@10 | +0.044 | +0.014 to +0.075 |
| lexical, current | FTS5 baseline | turn.ndcg@10 | +0.040 | +0.013 to +0.067 |
| lexical, current | FTS5 baseline | ask.turn.share | +0.101 | +0.065 to +0.138 |
| lexical + recency, current | FTS5 baseline | session.all@5 | +0.052 | +0.021 to +0.086 |
| lexical + recency, current | FTS5 baseline | turn.share@10 | +0.046 | +0.016 to +0.078 |
| lexical + recency, current | FTS5 baseline | turn.ndcg@10 | +0.041 | +0.013 to +0.069 |
| lexical + recency, current | FTS5 baseline | ask.turn.share | +0.106 | +0.069 to +0.144 |
| words (default without vectors), current | FTS5 baseline | session.all@5 | +0.043 | +0.009 to +0.077 |
| words (default without vectors), current | FTS5 baseline | turn.share@10 | +0.056 | +0.024 to +0.090 |
| words (default without vectors), current | FTS5 baseline | turn.ndcg@10 | +0.045 | +0.015 to +0.076 |
| words (default without vectors), current | FTS5 baseline | ask.turn.share | +0.141 | +0.100 to +0.183 |
| words + static, current | FTS5 baseline | session.all@5 | +0.090 | +0.052 to +0.129 |
| words + static, current | FTS5 baseline | turn.share@10 | +0.077 | +0.041 to +0.113 |
| words + static, current | FTS5 baseline | turn.ndcg@10 | +0.061 | +0.028 to +0.093 |
| words + static, current | FTS5 baseline | ask.turn.share | +0.180 | +0.135 to +0.227 |
| words + static, current | words (default without vectors), current | session.all@5 | +0.047 | +0.017 to +0.082 |
| words + static, current | words (default without vectors), current | turn.share@10 | +0.021 | -0.006 to +0.047 |
| words + static, current | words (default without vectors), current | turn.ndcg@10 | +0.016 | -0.003 to +0.034 |
| words + static, current | words (default without vectors), current | ask.turn.share | +0.039 | +0.011 to +0.069 |
| static only, current | FTS5 baseline | session.all@5 | +0.082 | +0.039 to +0.124 |
| static only, current | FTS5 baseline | turn.share@10 | +0.040 | -0.001 to +0.082 |
| static only, current | FTS5 baseline | turn.ndcg@10 | -0.010 | -0.047 to +0.027 |
| static only, current | FTS5 baseline | ask.turn.share | +0.106 | +0.058 to +0.155 |
| static only, current | words (default without vectors), current | session.all@5 | +0.039 | +0.004 to +0.073 |
| static only, current | words (default without vectors), current | turn.share@10 | -0.016 | -0.051 to +0.020 |
| static only, current | words (default without vectors), current | turn.ndcg@10 | -0.055 | -0.087 to -0.022 |
| static only, current | words (default without vectors), current | ask.turn.share | -0.035 | -0.075 to +0.004 |
| words + arctic-embed-xs, current | FTS5 baseline | session.all@5 | +0.107 | +0.069 to +0.146 |
| words + arctic-embed-xs, current | FTS5 baseline | turn.share@10 | +0.078 | +0.038 to +0.117 |
| words + arctic-embed-xs, current | FTS5 baseline | turn.ndcg@10 | +0.056 | +0.022 to +0.092 |
| words + arctic-embed-xs, current | FTS5 baseline | ask.turn.share | +0.166 | +0.119 to +0.212 |
| words + arctic-embed-xs, current | words (default without vectors), current | session.all@5 | +0.064 | +0.034 to +0.099 |
| words + arctic-embed-xs, current | words (default without vectors), current | turn.share@10 | +0.021 | -0.005 to +0.049 |
| words + arctic-embed-xs, current | words (default without vectors), current | turn.ndcg@10 | +0.011 | -0.013 to +0.036 |
| words + arctic-embed-xs, current | words (default without vectors), current | ask.turn.share | +0.024 | -0.004 to +0.054 |
| arctic-embed-xs only, current | FTS5 baseline | session.all@5 | +0.060 | +0.017 to +0.103 |
| arctic-embed-xs only, current | FTS5 baseline | turn.share@10 | -0.057 | -0.112 to -0.003 |
| arctic-embed-xs only, current | FTS5 baseline | turn.ndcg@10 | -0.117 | -0.163 to -0.070 |
| arctic-embed-xs only, current | FTS5 baseline | ask.turn.share | -0.004 | -0.063 to +0.054 |
| arctic-embed-xs only, current | words (default without vectors), current | session.all@5 | +0.017 | -0.021 to +0.056 |
| arctic-embed-xs only, current | words (default without vectors), current | turn.share@10 | -0.113 | -0.159 to -0.067 |
| arctic-embed-xs only, current | words (default without vectors), current | turn.ndcg@10 | -0.162 | -0.207 to -0.116 |
| arctic-embed-xs only, current | words (default without vectors), current | ask.turn.share | -0.145 | -0.195 to -0.095 |
| words + bge-small, current | FTS5 baseline | session.all@5 | +0.112 | +0.073 to +0.155 |
| words + bge-small, current | FTS5 baseline | turn.share@10 | +0.096 | +0.059 to +0.134 |
| words + bge-small, current | FTS5 baseline | turn.ndcg@10 | +0.067 | +0.032 to +0.102 |
| words + bge-small, current | FTS5 baseline | ask.turn.share | +0.192 | +0.145 to +0.240 |
| words + bge-small, current | words (default without vectors), current | session.all@5 | +0.069 | +0.039 to +0.103 |
| words + bge-small, current | words (default without vectors), current | turn.share@10 | +0.040 | +0.012 to +0.069 |
| words + bge-small, current | words (default without vectors), current | turn.ndcg@10 | +0.022 | -0.001 to +0.044 |
| words + bge-small, current | words (default without vectors), current | ask.turn.share | +0.051 | +0.023 to +0.080 |
| bge-small only, current | FTS5 baseline | session.all@5 | +0.099 | +0.056 to +0.142 |
| bge-small only, current | FTS5 baseline | turn.share@10 | +0.024 | -0.033 to +0.080 |
| bge-small only, current | FTS5 baseline | turn.ndcg@10 | -0.061 | -0.111 to -0.011 |
| bge-small only, current | FTS5 baseline | ask.turn.share | +0.090 | +0.028 to +0.149 |
| bge-small only, current | words (default without vectors), current | session.all@5 | +0.056 | +0.021 to +0.094 |
| bge-small only, current | words (default without vectors), current | turn.share@10 | -0.032 | -0.084 to +0.020 |
| bge-small only, current | words (default without vectors), current | turn.ndcg@10 | -0.106 | -0.152 to -0.059 |
| bge-small only, current | words (default without vectors), current | ask.turn.share | -0.052 | -0.109 to +0.004 |
| words + bge-small, order only, current | FTS5 baseline | session.all@5 | +0.086 | +0.052 to +0.124 |
| words + bge-small, order only, current | FTS5 baseline | turn.share@10 | +0.076 | +0.041 to +0.111 |
| words + bge-small, order only, current | FTS5 baseline | turn.ndcg@10 | +0.057 | +0.022 to +0.091 |
| words + bge-small, order only, current | FTS5 baseline | ask.turn.share | +0.166 | +0.123 to +0.210 |
| words + bge-small, order only, current | words (default without vectors), current | session.all@5 | +0.043 | +0.017 to +0.069 |
| words + bge-small, order only, current | words (default without vectors), current | turn.share@10 | +0.019 | -0.003 to +0.042 |
| words + bge-small, order only, current | words (default without vectors), current | turn.ndcg@10 | +0.012 | -0.009 to +0.032 |
| words + bge-small, order only, current | words (default without vectors), current | ask.turn.share | +0.024 | +0.005 to +0.045 |
| words + bge-small, RRF, current | FTS5 baseline | session.all@5 | +0.099 | +0.060 to +0.137 |
| words + bge-small, RRF, current | FTS5 baseline | turn.share@10 | +0.118 | +0.079 to +0.157 |
| words + bge-small, RRF, current | FTS5 baseline | turn.ndcg@10 | +0.053 | +0.016 to +0.091 |
| words + bge-small, RRF, current | FTS5 baseline | ask.turn.share | +0.195 | +0.147 to +0.242 |
| words + bge-small, RRF, current | words (default without vectors), current | session.all@5 | +0.056 | +0.030 to +0.086 |
| words + bge-small, RRF, current | words (default without vectors), current | turn.share@10 | +0.062 | +0.034 to +0.091 |
| words + bge-small, RRF, current | words (default without vectors), current | turn.ndcg@10 | +0.008 | -0.017 to +0.033 |
| words + bge-small, RRF, current | words (default without vectors), current | ask.turn.share | +0.053 | +0.023 to +0.085 |

#### Time

Milliseconds per history (ingest, without computing vectors) and per question with the default limit and budget.

| arm | settings | ingest p50 | query p50 | query p95 |
|---|---|---:|---:|---:|
| lexical | current | 60.7 | 0.70 | 1.05 |
| lexical + recency | current | 60.7 | 0.69 | 1.04 |
| words (default without vectors) | current | 60.7 | 0.84 | 1.19 |
| words + static | current | 70.3 | 1.17 | 1.56 |
| static only | current | 70.3 | 0.12 | 0.14 |
| words + arctic-embed-xs | current | 66.8 | 1.21 | 1.67 |
| arctic-embed-xs only | current | 66.8 | 0.12 | 0.14 |
| words + bge-small | current | 68.1 | 1.18 | 1.54 |
| bge-small only | current | 68.1 | 0.12 | 0.14 |
| words + bge-small, order only | current | 68.1 | 0.96 | 1.28 |
| words + bge-small, RRF | current | 68.1 | 1.11 | 1.48 |
| FTS5 baseline | fixed | 12.5 | 0.55 | 1.57 |

### LoCoMo

10 histories, 272 sessions, 5882 turns; 5 evidence labels name no turn.

#### sessions, test half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.642 | 0.891 | 0.539 | 0.720 | 0.768 | 0.842 | 0.824 | 0.752 | 0.767 |
| lexical + recency | current | 762 | 0.643 | 0.893 | 0.539 | 0.716 | 0.771 | 0.843 | 0.827 | 0.753 | 0.767 |
| words (default without vectors) | current | 762 | 0.676 | 0.909 | 0.570 | 0.737 | 0.786 | 0.847 | 0.842 | 0.777 | 0.787 |
| words + graph | current | 762 | 0.679 | 0.914 | 0.572 | 0.741 | 0.793 | 0.854 | 0.848 | 0.781 | 0.792 |
| words + static | current | 762 | 0.634 | 0.891 | 0.530 | 0.687 | 0.763 | 0.845 | 0.822 | 0.742 | 0.759 |
| static only | current | 762 | 0.321 | 0.636 | 0.262 | 0.407 | 0.513 | 0.675 | 0.566 | 0.464 | 0.504 |
| words + arctic-embed-xs | current | 762 | 0.683 | 0.903 | 0.578 | 0.743 | 0.786 | 0.871 | 0.840 | 0.783 | 0.798 |
| arctic-embed-xs only | current | 762 | 0.517 | 0.818 | 0.432 | 0.636 | 0.700 | 0.813 | 0.754 | 0.651 | 0.684 |
| words + bge-small | current | 762 | 0.696 | 0.926 | 0.583 | 0.766 | 0.808 | 0.880 | 0.864 | 0.798 | 0.811 |
| bge-small only | current | 762 | 0.487 | 0.804 | 0.399 | 0.601 | 0.688 | 0.807 | 0.742 | 0.629 | 0.666 |
| words + bge-small, order only | current | 762 | 0.688 | 0.912 | 0.580 | 0.759 | 0.793 | 0.858 | 0.848 | 0.788 | 0.800 |
| words + bge-small, RRF | current | 762 | 0.659 | 0.925 | 0.554 | 0.759 | 0.804 | 0.880 | 0.860 | 0.775 | 0.796 |
| FTS5 baseline | fixed | 762 | 0.521 | 0.817 | 0.447 | 0.617 | 0.686 | 0.796 | 0.746 | 0.649 | 0.677 |

#### turns, test half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.404 | 0.647 | 0.530 | 0.599 | 0.358 | 0.518 | 0.582 | 0.652 | 0.511 | 0.522 |
| lexical + recency | current | 762 | 0.401 | 0.650 | 0.532 | 0.596 | 0.358 | 0.515 | 0.584 | 0.647 | 0.510 | 0.520 |
| words (default without vectors) | current | 762 | 0.426 | 0.693 | 0.576 | 0.637 | 0.384 | 0.564 | 0.626 | 0.692 | 0.547 | 0.559 |
| words + graph | current | 762 | 0.426 | 0.689 | 0.574 | 0.637 | 0.383 | 0.565 | 0.623 | 0.691 | 0.547 | 0.559 |
| words + static | current | 762 | 0.384 | 0.638 | 0.528 | 0.614 | 0.342 | 0.507 | 0.574 | 0.668 | 0.501 | 0.516 |
| static only | current | 762 | 0.154 | 0.309 | 0.253 | 0.328 | 0.139 | 0.235 | 0.276 | 0.357 | 0.237 | 0.247 |
| words + arctic-embed-xs | current | 762 | 0.428 | 0.722 | 0.595 | 0.668 | 0.379 | 0.575 | 0.650 | 0.727 | 0.556 | 0.572 |
| arctic-embed-xs only | current | 762 | 0.324 | 0.575 | 0.461 | 0.551 | 0.285 | 0.448 | 0.508 | 0.606 | 0.441 | 0.454 |
| words + bge-small | current | 762 | 0.443 | 0.746 | 0.622 | 0.709 | 0.390 | 0.595 | 0.677 | 0.763 | 0.574 | 0.596 |
| bge-small only | current | 762 | 0.274 | 0.551 | 0.450 | 0.532 | 0.243 | 0.410 | 0.495 | 0.587 | 0.401 | 0.424 |
| words + bge-small, order only | current | 762 | 0.443 | 0.711 | 0.588 | 0.642 | 0.390 | 0.585 | 0.642 | 0.699 | 0.559 | 0.570 |
| words + bge-small, RRF | current | 762 | 0.417 | 0.730 | 0.609 | 0.695 | 0.367 | 0.581 | 0.662 | 0.752 | 0.556 | 0.579 |
| FTS5 baseline | fixed | 762 | 0.243 | 0.451 | 0.387 | 0.449 | 0.222 | 0.350 | 0.414 | 0.486 | 0.341 | 0.357 |

#### delivered, test half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 762 | 0.782 | 0.718 | 3336 | 0.007 | 0.096 | 0.209 | 135 | 0.669 | 1.000 |
| lexical + recency | current | 762 | 0.782 | 0.718 | 3336 | 0.007 | 0.096 | 0.209 | 135 | 0.669 | 1.000 |
| words (default without vectors) | current | 762 | 0.837 | 0.775 | 3725 | 0.007 | 0.096 | 0.209 | 135 | 0.669 | 1.000 |
| words + graph | current | 762 | 0.837 | 0.775 | 3732 | 0.007 | 0.096 | 0.211 | 180 | 0.550 | 1.000 |
| words + static | current | 762 | 0.858 | 0.789 | 3974 | 0.000 | 0.000 | 0.209 | 135 | 0.669 | 1.000 |
| static only | current | 762 | 0.680 | 0.609 | 3974 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + arctic-embed-xs | current | 762 | 0.884 | 0.824 | 3969 | 0.000 | 0.000 | 0.209 | 135 | 0.669 | 1.000 |
| arctic-embed-xs only | current | 762 | 0.787 | 0.715 | 3970 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small | current | 762 | 0.904 | 0.853 | 3969 | 0.000 | 0.000 | 0.209 | 135 | 0.669 | 1.000 |
| bge-small only | current | 762 | 0.812 | 0.746 | 3968 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small, order only | current | 762 | 0.799 | 0.736 | 3335 | 0.007 | 0.096 | 0.209 | 135 | 0.669 | 1.000 |
| words + bge-small, RRF | current | 762 | 0.913 | 0.853 | 3969 | 0.000 | 0.000 | 0.209 | 135 | 0.669 | 1.000 |
| FTS5 baseline | fixed | 762 | 0.538 | 0.486 | 1389 | 0.000 | - | - | - | - | - |

#### by question type, test half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | adversarial | 215 | 0.935 | 0.981 | 0.567 | 0.656 | 0.463 | 0.774 | 0.000 |
| lexical | multi-hop | 127 | 0.291 | 0.708 | 0.320 | 0.420 | 0.349 | 0.503 | 0.008 |
| lexical | open-domain | 48 | 0.447 | 0.642 | 0.264 | 0.319 | 0.252 | 0.359 | 0.062 |
| lexical | single-hop | 418 | 0.933 | 0.969 | 0.667 | 0.730 | 0.573 | 0.789 | 0.000 |
| lexical | temporal | 169 | 0.810 | 0.910 | 0.656 | 0.725 | 0.601 | 0.807 | 0.006 |
| lexical + recency | adversarial | 215 | 0.935 | 0.981 | 0.567 | 0.651 | 0.464 | 0.770 | 0.000 |
| lexical + recency | multi-hop | 127 | 0.291 | 0.705 | 0.317 | 0.419 | 0.345 | 0.503 | 0.008 |
| lexical + recency | open-domain | 48 | 0.447 | 0.642 | 0.264 | 0.317 | 0.253 | 0.359 | 0.062 |
| lexical + recency | single-hop | 418 | 0.938 | 0.971 | 0.671 | 0.722 | 0.572 | 0.789 | 0.000 |
| lexical + recency | temporal | 169 | 0.810 | 0.910 | 0.656 | 0.728 | 0.598 | 0.807 | 0.006 |
| words (default without vectors) | adversarial | 215 | 0.953 | 0.977 | 0.607 | 0.730 | 0.476 | 0.856 | 0.000 |
| words (default without vectors) | multi-hop | 127 | 0.315 | 0.711 | 0.334 | 0.443 | 0.365 | 0.536 | 0.008 |
| words (default without vectors) | open-domain | 48 | 0.468 | 0.642 | 0.285 | 0.328 | 0.250 | 0.412 | 0.062 |
| words (default without vectors) | single-hop | 418 | 0.943 | 0.974 | 0.732 | 0.789 | 0.631 | 0.866 | 0.000 |
| words (default without vectors) | temporal | 169 | 0.839 | 0.920 | 0.679 | 0.741 | 0.614 | 0.830 | 0.006 |
| words + graph | adversarial | 215 | 0.953 | 0.977 | 0.602 | 0.721 | 0.465 | 0.851 | 0.000 |
| words + graph | multi-hop | 127 | 0.323 | 0.711 | 0.334 | 0.443 | 0.364 | 0.536 | 0.008 |
| words + graph | open-domain | 48 | 0.489 | 0.652 | 0.285 | 0.328 | 0.250 | 0.412 | 0.062 |
| words + graph | single-hop | 418 | 0.950 | 0.981 | 0.730 | 0.789 | 0.630 | 0.866 | 0.000 |
| words + graph | temporal | 169 | 0.845 | 0.926 | 0.671 | 0.739 | 0.614 | 0.829 | 0.006 |
| words + static | adversarial | 215 | 0.907 | 0.958 | 0.442 | 0.556 | 0.316 | 0.770 | 0.000 |
| words + static | multi-hop | 127 | 0.244 | 0.718 | 0.286 | 0.385 | 0.309 | 0.549 | 0.000 |
| words + static | open-domain | 48 | 0.447 | 0.701 | 0.248 | 0.305 | 0.204 | 0.467 | 0.000 |
| words + static | single-hop | 418 | 0.928 | 0.967 | 0.685 | 0.784 | 0.600 | 0.876 | 0.000 |
| words + static | temporal | 169 | 0.833 | 0.922 | 0.605 | 0.695 | 0.550 | 0.845 | 0.000 |
| static only | adversarial | 215 | 0.614 | 0.758 | 0.093 | 0.133 | 0.077 | 0.365 | 0.000 |
| static only | multi-hop | 127 | 0.126 | 0.584 | 0.119 | 0.193 | 0.131 | 0.366 | 0.000 |
| static only | open-domain | 48 | 0.319 | 0.551 | 0.074 | 0.133 | 0.079 | 0.342 | 0.000 |
| static only | single-hop | 418 | 0.648 | 0.804 | 0.340 | 0.427 | 0.294 | 0.699 | 0.000 |
| static only | temporal | 169 | 0.524 | 0.730 | 0.294 | 0.371 | 0.265 | 0.643 | 0.000 |
| words + arctic-embed-xs | adversarial | 215 | 0.944 | 0.977 | 0.453 | 0.605 | 0.357 | 0.784 | 0.000 |
| words + arctic-embed-xs | multi-hop | 127 | 0.323 | 0.747 | 0.356 | 0.462 | 0.386 | 0.618 | 0.000 |
| words + arctic-embed-xs | open-domain | 48 | 0.489 | 0.774 | 0.312 | 0.397 | 0.261 | 0.548 | 0.000 |
| words + arctic-embed-xs | single-hop | 418 | 0.933 | 0.974 | 0.754 | 0.821 | 0.642 | 0.887 | 0.000 |
| words + arctic-embed-xs | temporal | 169 | 0.851 | 0.933 | 0.710 | 0.788 | 0.628 | 0.898 | 0.000 |
| arctic-embed-xs only | adversarial | 215 | 0.781 | 0.888 | 0.205 | 0.293 | 0.175 | 0.402 | 0.000 |
| arctic-embed-xs only | multi-hop | 127 | 0.260 | 0.690 | 0.281 | 0.387 | 0.306 | 0.532 | 0.000 |
| arctic-embed-xs only | open-domain | 48 | 0.404 | 0.707 | 0.248 | 0.313 | 0.200 | 0.491 | 0.000 |
| arctic-embed-xs only | single-hop | 418 | 0.852 | 0.933 | 0.569 | 0.675 | 0.498 | 0.765 | 0.000 |
| arctic-embed-xs only | temporal | 169 | 0.738 | 0.881 | 0.600 | 0.682 | 0.529 | 0.790 | 0.000 |
| words + bge-small | adversarial | 215 | 0.935 | 0.986 | 0.486 | 0.642 | 0.364 | 0.833 | 0.000 |
| words + bge-small | multi-hop | 127 | 0.323 | 0.767 | 0.383 | 0.481 | 0.400 | 0.670 | 0.000 |
| words + bge-small | open-domain | 48 | 0.574 | 0.747 | 0.319 | 0.418 | 0.285 | 0.582 | 0.000 |
| words + bge-small | single-hop | 418 | 0.952 | 0.976 | 0.780 | 0.864 | 0.664 | 0.916 | 0.000 |
| words + bge-small | temporal | 169 | 0.881 | 0.971 | 0.741 | 0.822 | 0.659 | 0.910 | 0.000 |
| bge-small only | adversarial | 215 | 0.740 | 0.870 | 0.128 | 0.247 | 0.124 | 0.502 | 0.000 |
| bge-small only | multi-hop | 127 | 0.283 | 0.736 | 0.333 | 0.427 | 0.324 | 0.596 | 0.000 |
| bge-small only | open-domain | 48 | 0.447 | 0.611 | 0.181 | 0.324 | 0.170 | 0.543 | 0.000 |
| bge-small only | single-hop | 418 | 0.813 | 0.907 | 0.540 | 0.628 | 0.449 | 0.792 | 0.000 |
| bge-small only | temporal | 169 | 0.750 | 0.896 | 0.595 | 0.678 | 0.510 | 0.800 | 0.000 |
| words + bge-small, order only | adversarial | 215 | 0.949 | 0.991 | 0.570 | 0.723 | 0.424 | 0.788 | 0.000 |
| words + bge-small, order only | multi-hop | 127 | 0.331 | 0.725 | 0.365 | 0.437 | 0.382 | 0.533 | 0.008 |
| words + bge-small, order only | open-domain | 48 | 0.468 | 0.642 | 0.303 | 0.333 | 0.244 | 0.348 | 0.062 |
| words + bge-small, order only | single-hop | 418 | 0.947 | 0.974 | 0.738 | 0.783 | 0.632 | 0.805 | 0.000 |
| words + bge-small, order only | temporal | 169 | 0.851 | 0.956 | 0.706 | 0.790 | 0.650 | 0.823 | 0.006 |
| words + bge-small, RRF | adversarial | 215 | 0.926 | 0.991 | 0.537 | 0.728 | 0.389 | 0.874 | 0.000 |
| words + bge-small, RRF | multi-hop | 127 | 0.362 | 0.777 | 0.372 | 0.478 | 0.402 | 0.649 | 0.000 |
| words + bge-small, RRF | open-domain | 48 | 0.468 | 0.739 | 0.308 | 0.377 | 0.258 | 0.526 | 0.000 |
| words + bge-small, RRF | single-hop | 418 | 0.950 | 0.981 | 0.766 | 0.857 | 0.647 | 0.927 | 0.000 |
| words + bge-small, RRF | temporal | 169 | 0.869 | 0.963 | 0.723 | 0.805 | 0.633 | 0.913 | 0.000 |
| FTS5 baseline | adversarial | 215 | 0.888 | 0.949 | 0.535 | 0.633 | 0.459 | 0.633 | 0.000 |
| FTS5 baseline | multi-hop | 127 | 0.173 | 0.629 | 0.110 | 0.179 | 0.126 | 0.179 | 0.000 |
| FTS5 baseline | open-domain | 48 | 0.319 | 0.627 | 0.131 | 0.164 | 0.126 | 0.164 | 0.000 |
| FTS5 baseline | single-hop | 418 | 0.868 | 0.938 | 0.521 | 0.603 | 0.442 | 0.603 | 0.000 |
| FTS5 baseline | temporal | 169 | 0.720 | 0.876 | 0.458 | 0.516 | 0.383 | 0.516 | 0.000 |

<details><summary>Development half</summary>

#### sessions, development half

| arm | settings | questions | any@1 | any@5 | all@1 | all@3 | all@5 | all@10 | share@5 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.670 | 0.899 | 0.557 | 0.729 | 0.775 | 0.855 | 0.835 | 0.773 | 0.786 |
| lexical + recency | current | 778 | 0.666 | 0.898 | 0.556 | 0.728 | 0.778 | 0.855 | 0.835 | 0.770 | 0.785 |
| words (default without vectors) | current | 778 | 0.724 | 0.921 | 0.603 | 0.751 | 0.800 | 0.867 | 0.858 | 0.811 | 0.816 |
| words + graph | current | 778 | 0.728 | 0.925 | 0.606 | 0.752 | 0.803 | 0.871 | 0.861 | 0.814 | 0.819 |
| words + static | current | 778 | 0.657 | 0.898 | 0.555 | 0.710 | 0.766 | 0.862 | 0.829 | 0.765 | 0.781 |
| static only | current | 778 | 0.328 | 0.632 | 0.267 | 0.395 | 0.512 | 0.666 | 0.567 | 0.464 | 0.503 |
| words + arctic-embed-xs | current | 778 | 0.734 | 0.928 | 0.608 | 0.760 | 0.804 | 0.894 | 0.864 | 0.821 | 0.831 |
| arctic-embed-xs only | current | 778 | 0.554 | 0.834 | 0.448 | 0.636 | 0.711 | 0.817 | 0.771 | 0.679 | 0.705 |
| words + bge-small | current | 778 | 0.734 | 0.943 | 0.604 | 0.764 | 0.825 | 0.902 | 0.884 | 0.821 | 0.835 |
| bge-small only | current | 778 | 0.498 | 0.818 | 0.394 | 0.601 | 0.701 | 0.837 | 0.756 | 0.638 | 0.678 |
| words + bge-small, order only | current | 778 | 0.725 | 0.919 | 0.595 | 0.756 | 0.804 | 0.871 | 0.860 | 0.811 | 0.819 |
| words + bge-small, RRF | current | 778 | 0.677 | 0.937 | 0.560 | 0.747 | 0.815 | 0.902 | 0.875 | 0.788 | 0.812 |
| FTS5 baseline | fixed | 778 | 0.551 | 0.835 | 0.459 | 0.617 | 0.711 | 0.803 | 0.766 | 0.675 | 0.696 |

#### turns, development half

| arm | settings | questions | any@1 | any@5 | all@5 | all@10 | share@1 | share@3 | share@5 | share@10 | MRR | nDCG@10 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.434 | 0.644 | 0.514 | 0.591 | 0.385 | 0.525 | 0.573 | 0.655 | 0.533 | 0.537 |
| lexical + recency | current | 778 | 0.437 | 0.644 | 0.514 | 0.590 | 0.389 | 0.528 | 0.573 | 0.653 | 0.534 | 0.538 |
| words (default without vectors) | current | 778 | 0.472 | 0.705 | 0.560 | 0.623 | 0.417 | 0.568 | 0.626 | 0.694 | 0.575 | 0.577 |
| words + graph | current | 778 | 0.471 | 0.702 | 0.559 | 0.623 | 0.416 | 0.567 | 0.624 | 0.694 | 0.573 | 0.576 |
| words + static | current | 778 | 0.405 | 0.663 | 0.525 | 0.592 | 0.362 | 0.529 | 0.584 | 0.656 | 0.521 | 0.527 |
| static only | current | 778 | 0.170 | 0.333 | 0.271 | 0.332 | 0.152 | 0.234 | 0.297 | 0.367 | 0.249 | 0.257 |
| words + arctic-embed-xs | current | 778 | 0.474 | 0.733 | 0.585 | 0.684 | 0.414 | 0.587 | 0.654 | 0.753 | 0.594 | 0.604 |
| arctic-embed-xs only | current | 778 | 0.342 | 0.590 | 0.459 | 0.532 | 0.292 | 0.448 | 0.516 | 0.600 | 0.458 | 0.461 |
| words + bge-small | current | 778 | 0.479 | 0.761 | 0.609 | 0.692 | 0.418 | 0.595 | 0.679 | 0.760 | 0.598 | 0.610 |
| bge-small only | current | 778 | 0.307 | 0.556 | 0.439 | 0.532 | 0.261 | 0.416 | 0.491 | 0.597 | 0.426 | 0.439 |
| words + bge-small, order only | current | 778 | 0.474 | 0.716 | 0.572 | 0.618 | 0.413 | 0.582 | 0.638 | 0.686 | 0.577 | 0.578 |
| words + bge-small, RRF | current | 778 | 0.431 | 0.738 | 0.603 | 0.697 | 0.375 | 0.587 | 0.664 | 0.762 | 0.570 | 0.590 |
| FTS5 baseline | fixed | 778 | 0.239 | 0.461 | 0.377 | 0.445 | 0.213 | 0.356 | 0.412 | 0.492 | 0.344 | 0.357 |

#### delivered, development half

| arm | settings | questions | ask any | ask share | ask characters | ask nothing | ask foreign nothing | inject any | inject characters | inject nothing | inject foreign nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | current | 778 | 0.783 | 0.713 | 3229 | 0.000 | 0.086 | 0.243 | 139 | 0.640 | 1.000 |
| lexical + recency | current | 778 | 0.786 | 0.716 | 3229 | 0.000 | 0.086 | 0.243 | 139 | 0.640 | 1.000 |
| words (default without vectors) | current | 778 | 0.843 | 0.780 | 3657 | 0.000 | 0.086 | 0.243 | 139 | 0.640 | 1.000 |
| words + graph | current | 778 | 0.843 | 0.779 | 3664 | 0.000 | 0.086 | 0.245 | 174 | 0.536 | 1.000 |
| words + static | current | 778 | 0.867 | 0.790 | 3974 | 0.000 | 0.000 | 0.243 | 139 | 0.640 | 1.000 |
| static only | current | 778 | 0.672 | 0.592 | 3974 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + arctic-embed-xs | current | 778 | 0.907 | 0.841 | 3970 | 0.000 | 0.000 | 0.243 | 139 | 0.640 | 1.000 |
| arctic-embed-xs only | current | 778 | 0.812 | 0.738 | 3972 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small | current | 778 | 0.914 | 0.852 | 3970 | 0.000 | 0.000 | 0.243 | 139 | 0.640 | 1.000 |
| bge-small only | current | 778 | 0.830 | 0.756 | 3969 | 0.000 | 0.000 | 0.000 | 0 | 1.000 | 1.000 |
| words + bge-small, order only | current | 778 | 0.795 | 0.725 | 3228 | 0.000 | 0.086 | 0.243 | 139 | 0.640 | 1.000 |
| words + bge-small, RRF | current | 778 | 0.924 | 0.864 | 3970 | 0.000 | 0.000 | 0.243 | 139 | 0.640 | 1.000 |
| FTS5 baseline | fixed | 778 | 0.546 | 0.492 | 1369 | 0.000 | - | - | - | - | - |

#### by question type, development half

| arm | type | questions | session all@5 | session share@10 | turn share@5 | turn share@10 | turn nDCG@10 | ask share | ask nothing |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| lexical | adversarial | 231 | 0.939 | 0.970 | 0.502 | 0.641 | 0.431 | 0.749 | 0.000 |
| lexical | multi-hop | 155 | 0.348 | 0.763 | 0.293 | 0.410 | 0.320 | 0.520 | 0.000 |
| lexical | open-domain | 48 | 0.422 | 0.617 | 0.306 | 0.400 | 0.314 | 0.422 | 0.000 |
| lexical | single-hop | 423 | 0.927 | 0.972 | 0.639 | 0.715 | 0.584 | 0.771 | 0.000 |
| lexical | temporal | 152 | 0.895 | 0.938 | 0.754 | 0.811 | 0.696 | 0.836 | 0.000 |
| lexical + recency | adversarial | 231 | 0.939 | 0.970 | 0.500 | 0.645 | 0.432 | 0.749 | 0.000 |
| lexical + recency | multi-hop | 155 | 0.361 | 0.765 | 0.290 | 0.410 | 0.318 | 0.520 | 0.000 |
| lexical + recency | open-domain | 48 | 0.422 | 0.617 | 0.306 | 0.400 | 0.316 | 0.422 | 0.000 |
| lexical + recency | single-hop | 423 | 0.927 | 0.972 | 0.639 | 0.713 | 0.587 | 0.775 | 0.000 |
| lexical + recency | temporal | 152 | 0.895 | 0.938 | 0.758 | 0.811 | 0.695 | 0.836 | 0.000 |
| words (default without vectors) | adversarial | 231 | 0.948 | 0.970 | 0.569 | 0.727 | 0.441 | 0.861 | 0.000 |
| words (default without vectors) | multi-hop | 155 | 0.387 | 0.767 | 0.320 | 0.427 | 0.334 | 0.565 | 0.000 |
| words (default without vectors) | open-domain | 48 | 0.422 | 0.635 | 0.350 | 0.400 | 0.338 | 0.456 | 0.000 |
| words (default without vectors) | single-hop | 423 | 0.953 | 0.983 | 0.707 | 0.775 | 0.640 | 0.872 | 0.000 |
| words (default without vectors) | temporal | 152 | 0.908 | 0.951 | 0.794 | 0.825 | 0.719 | 0.840 | 0.000 |
| words + graph | adversarial | 231 | 0.957 | 0.974 | 0.565 | 0.727 | 0.434 | 0.857 | 0.000 |
| words + graph | multi-hop | 155 | 0.387 | 0.767 | 0.317 | 0.427 | 0.334 | 0.565 | 0.000 |
| words + graph | open-domain | 48 | 0.422 | 0.635 | 0.350 | 0.400 | 0.338 | 0.444 | 0.000 |
| words + graph | single-hop | 423 | 0.955 | 0.986 | 0.704 | 0.775 | 0.639 | 0.872 | 0.000 |
| words + graph | temporal | 152 | 0.914 | 0.964 | 0.794 | 0.825 | 0.716 | 0.840 | 0.000 |
| words + static | adversarial | 231 | 0.900 | 0.948 | 0.344 | 0.494 | 0.272 | 0.792 | 0.000 |
| words + static | multi-hop | 155 | 0.297 | 0.759 | 0.274 | 0.378 | 0.284 | 0.564 | 0.000 |
| words + static | open-domain | 48 | 0.444 | 0.691 | 0.328 | 0.411 | 0.322 | 0.504 | 0.000 |
| words + static | single-hop | 423 | 0.931 | 0.974 | 0.667 | 0.733 | 0.588 | 0.865 | 0.000 |
| words + static | temporal | 152 | 0.882 | 0.955 | 0.747 | 0.797 | 0.668 | 0.895 | 0.000 |
| static only | adversarial | 231 | 0.632 | 0.810 | 0.102 | 0.132 | 0.077 | 0.340 | 0.000 |
| static only | multi-hop | 155 | 0.077 | 0.500 | 0.090 | 0.140 | 0.100 | 0.351 | 0.000 |
| static only | open-domain | 48 | 0.311 | 0.596 | 0.163 | 0.163 | 0.120 | 0.415 | 0.000 |
| static only | single-hop | 423 | 0.648 | 0.818 | 0.346 | 0.429 | 0.297 | 0.656 | 0.000 |
| static only | temporal | 152 | 0.638 | 0.788 | 0.411 | 0.487 | 0.344 | 0.708 | 0.000 |
| words + arctic-embed-xs | adversarial | 231 | 0.909 | 0.957 | 0.390 | 0.539 | 0.309 | 0.755 | 0.000 |
| words + arctic-embed-xs | multi-hop | 155 | 0.400 | 0.821 | 0.332 | 0.489 | 0.388 | 0.644 | 0.000 |
| words + arctic-embed-xs | open-domain | 48 | 0.489 | 0.730 | 0.411 | 0.498 | 0.397 | 0.606 | 0.000 |
| words + arctic-embed-xs | single-hop | 423 | 0.946 | 0.988 | 0.734 | 0.838 | 0.658 | 0.913 | 0.000 |
| words + arctic-embed-xs | temporal | 152 | 0.914 | 0.974 | 0.828 | 0.859 | 0.734 | 0.909 | 0.000 |
| arctic-embed-xs only | adversarial | 231 | 0.749 | 0.874 | 0.149 | 0.210 | 0.133 | 0.338 | 0.000 |
| arctic-embed-xs only | multi-hop | 155 | 0.329 | 0.763 | 0.281 | 0.394 | 0.314 | 0.556 | 0.000 |
| arctic-embed-xs only | open-domain | 48 | 0.511 | 0.672 | 0.350 | 0.415 | 0.299 | 0.550 | 0.000 |
| arctic-embed-xs only | single-hop | 423 | 0.823 | 0.924 | 0.561 | 0.651 | 0.485 | 0.799 | 0.000 |
| arctic-embed-xs only | temporal | 152 | 0.849 | 0.898 | 0.679 | 0.721 | 0.593 | 0.809 | 0.000 |
| words + bge-small | adversarial | 231 | 0.926 | 0.974 | 0.418 | 0.621 | 0.340 | 0.807 | 0.000 |
| words + bge-small | multi-hop | 155 | 0.432 | 0.846 | 0.387 | 0.495 | 0.383 | 0.661 | 0.000 |
| words + bge-small | open-domain | 48 | 0.467 | 0.780 | 0.485 | 0.561 | 0.443 | 0.630 | 0.000 |
| words + bge-small | single-hop | 423 | 0.960 | 0.983 | 0.764 | 0.833 | 0.661 | 0.925 | 0.000 |
| words + bge-small | temporal | 152 | 0.954 | 0.997 | 0.799 | 0.883 | 0.749 | 0.908 | 0.000 |
| bge-small only | adversarial | 231 | 0.810 | 0.892 | 0.154 | 0.229 | 0.130 | 0.444 | 0.000 |
| bge-small only | multi-hop | 155 | 0.323 | 0.787 | 0.289 | 0.403 | 0.300 | 0.586 | 0.000 |
| bge-small only | open-domain | 48 | 0.444 | 0.796 | 0.324 | 0.426 | 0.321 | 0.591 | 0.000 |
| bge-small only | single-hop | 423 | 0.820 | 0.920 | 0.541 | 0.651 | 0.460 | 0.802 | 0.000 |
| bge-small only | temporal | 152 | 0.829 | 0.911 | 0.609 | 0.697 | 0.559 | 0.849 | 0.000 |
| words + bge-small, order only | adversarial | 231 | 0.922 | 0.970 | 0.487 | 0.695 | 0.395 | 0.801 | 0.000 |
| words + bge-small, order only | multi-hop | 155 | 0.419 | 0.791 | 0.350 | 0.442 | 0.360 | 0.523 | 0.000 |
| words + bge-small, order only | open-domain | 48 | 0.444 | 0.656 | 0.370 | 0.393 | 0.337 | 0.430 | 0.000 |
| words + bge-small, order only | single-hop | 423 | 0.943 | 0.983 | 0.714 | 0.757 | 0.627 | 0.786 | 0.000 |
| words + bge-small, order only | temporal | 152 | 0.914 | 0.938 | 0.798 | 0.826 | 0.733 | 0.846 | 0.000 |
| words + bge-small, RRF | adversarial | 231 | 0.926 | 0.983 | 0.500 | 0.734 | 0.380 | 0.924 | 0.000 |
| words + bge-small, RRF | multi-hop | 155 | 0.387 | 0.832 | 0.333 | 0.482 | 0.369 | 0.651 | 0.000 |
| words + bge-small, RRF | open-domain | 48 | 0.511 | 0.780 | 0.472 | 0.531 | 0.413 | 0.637 | 0.000 |
| words + bge-small, RRF | single-hop | 423 | 0.957 | 0.993 | 0.756 | 0.858 | 0.646 | 0.948 | 0.000 |
| words + bge-small, RRF | temporal | 152 | 0.947 | 0.990 | 0.804 | 0.849 | 0.712 | 0.911 | 0.000 |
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
| lexical, current | FTS5 baseline | session.all@5 | +0.083 | +0.055 to +0.111 |
| lexical, current | FTS5 baseline | turn.share@10 | +0.166 | +0.139 to +0.193 |
| lexical, current | FTS5 baseline | turn.ndcg@10 | +0.165 | +0.144 to +0.186 |
| lexical, current | FTS5 baseline | ask.turn.share | +0.232 | +0.203 to +0.261 |
| lexical + recency, current | FTS5 baseline | session.all@5 | +0.086 | +0.058 to +0.113 |
| lexical + recency, current | FTS5 baseline | turn.share@10 | +0.161 | +0.134 to +0.189 |
| lexical + recency, current | FTS5 baseline | turn.ndcg@10 | +0.163 | +0.142 to +0.185 |
| lexical + recency, current | FTS5 baseline | ask.turn.share | +0.232 | +0.203 to +0.261 |
| words (default without vectors), current | FTS5 baseline | session.all@5 | +0.100 | +0.074 to +0.128 |
| words (default without vectors), current | FTS5 baseline | turn.share@10 | +0.206 | +0.178 to +0.234 |
| words (default without vectors), current | FTS5 baseline | turn.ndcg@10 | +0.202 | +0.181 to +0.224 |
| words (default without vectors), current | FTS5 baseline | ask.turn.share | +0.289 | +0.259 to +0.319 |
| words + graph, current | FTS5 baseline | session.all@5 | +0.108 | +0.080 to +0.136 |
| words + graph, current | FTS5 baseline | turn.share@10 | +0.205 | +0.177 to +0.234 |
| words + graph, current | FTS5 baseline | turn.ndcg@10 | +0.202 | +0.180 to +0.224 |
| words + graph, current | FTS5 baseline | ask.turn.share | +0.289 | +0.259 to +0.319 |
| words + graph, current | words (default without vectors), current | session.all@5 | +0.008 | +0.003 to +0.014 |
| words + graph, current | words (default without vectors), current | turn.share@10 | -0.000 | -0.004 to +0.003 |
| words + graph, current | words (default without vectors), current | turn.ndcg@10 | -0.000 | -0.002 to +0.002 |
| words + graph, current | words (default without vectors), current | ask.turn.share | -0.000 | -0.002 to +0.001 |
| words + static, current | FTS5 baseline | session.all@5 | +0.078 | +0.050 to +0.107 |
| words + static, current | FTS5 baseline | turn.share@10 | +0.182 | +0.152 to +0.212 |
| words + static, current | FTS5 baseline | turn.ndcg@10 | +0.159 | +0.136 to +0.181 |
| words + static, current | FTS5 baseline | ask.turn.share | +0.303 | +0.272 to +0.334 |
| words + static, current | words (default without vectors), current | session.all@5 | -0.022 | -0.042 to -0.003 |
| words + static, current | words (default without vectors), current | turn.share@10 | -0.024 | -0.046 to -0.002 |
| words + static, current | words (default without vectors), current | turn.ndcg@10 | -0.043 | -0.060 to -0.027 |
| words + static, current | words (default without vectors), current | ask.turn.share | +0.014 | -0.005 to +0.033 |
| static only, current | FTS5 baseline | session.all@5 | -0.172 | -0.208 to -0.136 |
| static only, current | FTS5 baseline | turn.share@10 | -0.129 | -0.162 to -0.096 |
| static only, current | FTS5 baseline | turn.ndcg@10 | -0.110 | -0.134 to -0.085 |
| static only, current | FTS5 baseline | ask.turn.share | +0.123 | +0.089 to +0.157 |
| static only, current | words (default without vectors), current | session.all@5 | -0.272 | -0.307 to -0.237 |
| static only, current | words (default without vectors), current | turn.share@10 | -0.335 | -0.369 to -0.301 |
| static only, current | words (default without vectors), current | turn.ndcg@10 | -0.312 | -0.339 to -0.285 |
| static only, current | words (default without vectors), current | ask.turn.share | -0.166 | -0.198 to -0.135 |
| words + arctic-embed-xs, current | FTS5 baseline | session.all@5 | +0.100 | +0.070 to +0.130 |
| words + arctic-embed-xs, current | FTS5 baseline | turn.share@10 | +0.241 | +0.210 to +0.272 |
| words + arctic-embed-xs, current | FTS5 baseline | turn.ndcg@10 | +0.216 | +0.191 to +0.240 |
| words + arctic-embed-xs, current | FTS5 baseline | ask.turn.share | +0.338 | +0.305 to +0.370 |
| words + arctic-embed-xs, current | words (default without vectors), current | session.all@5 | +0.000 | -0.018 to +0.018 |
| words + arctic-embed-xs, current | words (default without vectors), current | turn.share@10 | +0.035 | +0.012 to +0.058 |
| words + arctic-embed-xs, current | words (default without vectors), current | turn.ndcg@10 | +0.013 | -0.002 to +0.029 |
| words + arctic-embed-xs, current | words (default without vectors), current | ask.turn.share | +0.049 | +0.029 to +0.068 |
| arctic-embed-xs only, current | FTS5 baseline | session.all@5 | +0.014 | -0.018 to +0.047 |
| arctic-embed-xs only, current | FTS5 baseline | turn.share@10 | +0.120 | +0.084 to +0.155 |
| arctic-embed-xs only, current | FTS5 baseline | turn.ndcg@10 | +0.097 | +0.069 to +0.125 |
| arctic-embed-xs only, current | FTS5 baseline | ask.turn.share | +0.229 | +0.193 to +0.264 |
| arctic-embed-xs only, current | words (default without vectors), current | session.all@5 | -0.086 | -0.113 to -0.059 |
| arctic-embed-xs only, current | words (default without vectors), current | turn.share@10 | -0.086 | -0.118 to -0.054 |
| arctic-embed-xs only, current | words (default without vectors), current | turn.ndcg@10 | -0.105 | -0.131 to -0.079 |
| arctic-embed-xs only, current | words (default without vectors), current | ask.turn.share | -0.060 | -0.091 to -0.032 |
| words + bge-small, current | FTS5 baseline | session.all@5 | +0.122 | +0.093 to +0.153 |
| words + bge-small, current | FTS5 baseline | turn.share@10 | +0.277 | +0.246 to +0.309 |
| words + bge-small, current | FTS5 baseline | turn.ndcg@10 | +0.239 | +0.215 to +0.262 |
| words + bge-small, current | FTS5 baseline | ask.turn.share | +0.367 | +0.335 to +0.399 |
| words + bge-small, current | words (default without vectors), current | session.all@5 | +0.022 | +0.003 to +0.042 |
| words + bge-small, current | words (default without vectors), current | turn.share@10 | +0.071 | +0.050 to +0.094 |
| words + bge-small, current | words (default without vectors), current | turn.ndcg@10 | +0.037 | +0.022 to +0.051 |
| words + bge-small, current | words (default without vectors), current | ask.turn.share | +0.078 | +0.059 to +0.098 |
| bge-small only, current | FTS5 baseline | session.all@5 | +0.003 | -0.030 to +0.036 |
| bge-small only, current | FTS5 baseline | turn.share@10 | +0.101 | +0.064 to +0.137 |
| bge-small only, current | FTS5 baseline | turn.ndcg@10 | +0.067 | +0.039 to +0.095 |
| bge-small only, current | FTS5 baseline | ask.turn.share | +0.260 | +0.223 to +0.296 |
| bge-small only, current | words (default without vectors), current | session.all@5 | -0.097 | -0.126 to -0.068 |
| bge-small only, current | words (default without vectors), current | turn.share@10 | -0.105 | -0.138 to -0.071 |
| bge-small only, current | words (default without vectors), current | turn.ndcg@10 | -0.135 | -0.162 to -0.108 |
| bge-small only, current | words (default without vectors), current | ask.turn.share | -0.029 | -0.059 to -0.001 |
| words + bge-small, order only, current | FTS5 baseline | session.all@5 | +0.108 | +0.079 to +0.137 |
| words + bge-small, order only, current | FTS5 baseline | turn.share@10 | +0.213 | +0.184 to +0.242 |
| words + bge-small, order only, current | FTS5 baseline | turn.ndcg@10 | +0.213 | +0.190 to +0.237 |
| words + bge-small, order only, current | FTS5 baseline | ask.turn.share | +0.250 | +0.220 to +0.279 |
| words + bge-small, order only, current | words (default without vectors), current | session.all@5 | +0.008 | -0.009 to +0.025 |
| words + bge-small, order only, current | words (default without vectors), current | turn.share@10 | +0.007 | -0.009 to +0.024 |
| words + bge-small, order only, current | words (default without vectors), current | turn.ndcg@10 | +0.011 | -0.002 to +0.024 |
| words + bge-small, order only, current | words (default without vectors), current | ask.turn.share | -0.039 | -0.057 to -0.023 |
| words + bge-small, RRF, current | FTS5 baseline | session.all@5 | +0.118 | +0.091 to +0.146 |
| words + bge-small, RRF, current | FTS5 baseline | turn.share@10 | +0.266 | +0.235 to +0.298 |
| words + bge-small, RRF, current | FTS5 baseline | turn.ndcg@10 | +0.222 | +0.198 to +0.245 |
| words + bge-small, RRF, current | FTS5 baseline | ask.turn.share | +0.367 | +0.334 to +0.398 |
| words + bge-small, RRF, current | words (default without vectors), current | session.all@5 | +0.018 | +0.001 to +0.037 |
| words + bge-small, RRF, current | words (default without vectors), current | turn.share@10 | +0.061 | +0.039 to +0.083 |
| words + bge-small, RRF, current | words (default without vectors), current | turn.ndcg@10 | +0.020 | +0.004 to +0.036 |
| words + bge-small, RRF, current | words (default without vectors), current | ask.turn.share | +0.078 | +0.058 to +0.097 |

#### Time

Milliseconds per history (ingest, without computing vectors) and per question with the default limit and budget.

| arm | settings | ingest p50 | query p50 | query p95 |
|---|---|---:|---:|---:|
| lexical | current | 19.4 | 0.55 | 0.79 |
| lexical + recency | current | 19.4 | 0.55 | 0.79 |
| words (default without vectors) | current | 19.4 | 0.66 | 0.94 |
| words + graph | current | 25.7 | 0.74 | 1.03 |
| words + static | current | 25.5 | 0.95 | 1.20 |
| static only | current | 25.5 | 0.13 | 0.15 |
| words + arctic-embed-xs | current | 22.5 | 0.94 | 1.18 |
| arctic-embed-xs only | current | 22.5 | 0.12 | 0.14 |
| words + bge-small | current | 22.1 | 0.92 | 1.16 |
| bge-small only | current | 22.1 | 0.11 | 0.14 |
| words + bge-small, order only | current | 22.1 | 0.72 | 0.98 |
| words + bge-small, RRF | current | 22.1 | 0.92 | 1.16 |
| FTS5 baseline | fixed | 4.3 | 0.34 | 0.60 |

### Tuning, development half

- Commit: `ebf46150e6`, sources `ad2776928f5d9fb3`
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

Gates on similarity, minishlab/potion-retrieval-32M, `Mode::Ask`, `evidence_terms` 6, at least 1 terms: best balance
0.407.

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

Gates on similarity, minishlab/potion-retrieval-32M, `Mode::Inject`, `evidence_terms` 6, at least 1 terms: best
balance 0.684.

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

Gates on similarity, Snowflake/snowflake-arctic-embed-xs, `Mode::Ask`, `evidence_terms` 6, at least 1 terms: best
balance 0.402.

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

Gates on similarity, Snowflake/snowflake-arctic-embed-xs, `Mode::Inject`, `evidence_terms` 6, at least 1 terms: best
balance 0.671.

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

### Speed

- Commit: `9d43729aa7`, sources `e7ecb04d93ad7f83`
- Date: 2026-12-24
- Machine: Apple M5 Ultra, 30 cores, 96 GiB, macOS 27.2.1
- Compiler: rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)

Latencies are p50 / p95 / p99 in milliseconds.

| passages | system | ingest, passages/s | in batches, passages/s | text, MiB | file, MiB | short query | long query |
|---:|---|---:|---:|---:|---:|---:|---:|
| 10000 | memoryd | 12794 | 16709 | 6 | 18 | 0.47 / 2.30 / 9.36 | 3.15 / 5.90 / 6.40 |
| 10000 | FTS5 baseline | 36225 | 79991 | 6 | 15 | 2.76 / 4.26 / 4.65 | 10.72 / 14.84 / 16.16 |
| 100000 | memoryd | 11070 | 14937 | 58 | 127 | 3.72 / 23.05 / 64.65 | 28.69 / 59.83 / 66.64 |
| 100000 | FTS5 baseline | 28444 | 63396 | 58 | 105 | 31.03 / 48.13 / 51.95 | 110.77 / 152.94 / 166.23 |
| 1000000 | memoryd | 10295 | 14020 | 584 | 1204 | 34.69 / 167.08 / 329.76 | 197.93 / 246.44 / 263.23 |
| 1000000 | FTS5 baseline | 24276 | 49327 | 584 | 979 | 310.95 / 478.84 / 520.24 | 1092.51 / 1498.37 / 1623.52 |

| passages | vectors stored/s | file with vectors, MiB | first dense search, ms | dense search | short query and vector | long query and vector | short, vector, reranker |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 10000 | 113572 | 40 | 6.0 | 0.35 / 0.37 / 0.40 | 0.85 / 2.78 / 9.63 | 3.58 / 6.35 / 6.99 | 192.82 / 204.81 / 285.03 |
| 100000 | 127547 | 324 | 57.2 | 1.44 / 1.52 / 1.58 | 5.63 / 25.06 / 66.96 | 30.49 / 61.51 / 69.27 | 199.45 / 215.60 / 264.42 |
| 1000000 | 124971 | 3164 | 598.6 | 12.31 / 12.73 / 13.17 | 47.89 / 181.93 / 347.92 | 211.24 / 260.12 / 278.37 | 255.16 / 357.61 / 492.72 |

The same text as turns of conversations, words only.

| turns | stored/s | short query | long query |
|---:|---:|---:|---:|
| 10000 | 11080 | 1.08 / 3.00 / 9.84 | 3.77 / 6.54 / 7.00 |
| 100000 | 9772 | 4.48 / 23.68 / 66.22 | 28.80 / 59.20 / 66.20 |
| 1000000 | 9109 | 36.47 / 170.95 / 329.73 | 201.36 / 252.01 / 269.76 |

<!-- results: end -->
