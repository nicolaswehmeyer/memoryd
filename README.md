<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.svg">
  <img src="assets/logo/logo.svg" alt="memoryd" width="315">
</picture>

[![CI](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-08665B)](#licence)

memoryd is long-term memory for AI agents: one SQLite file that holds documents, conversations and a temporal knowledge
graph, and searches them together.

Text is stored word for word, and every fact has a time and can name its source. A search uses SQLite FTS5 and the
graph, returns no more characters than its budget, and returns nothing when no item contains enough of the query.
Deleting a source also deletes its index entries, its vectors and the facts found in it.

memoryd calls no model, needs no vector database and has no network code. The caller states the facts, and can supply
vectors for hybrid search. It is a Rust library, a command line tool with an MCP server, and bindings for Node.js and
Python.

Results on the test halves of two public benchmarks, against plain FTS5 over the raw conversation turns:

- LoCoMo: the first ten turns hold 0.606 of the evidence, against 0.486.
- LongMemEval: 0.775 against 0.770, which is no measurable difference. Whole sessions are found more often.
- The knowledge graph and vectors add little on either benchmark.
- For every unanswerable question of the benchmarks, a search in the default mode still returned something.

These numbers say whether a search returns the text with the answer. They are not question-answering accuracy, and they
are not comparable with numbers other projects publish. [Tables](#benchmarks), [weak spots](#where-it-is-weak).

## Quickstart

memoryd 0.1 is not on crates.io, npm or PyPI yet. Building it from source needs Rust 1.89 or later and a C compiler,
which compiles the bundled SQLite.

```sh
git clone https://github.com/nicolaswehmeyer/memoryd
cd memoryd
cargo install --locked --path crates/memoryd-cli
```

The repository has invented notes to try it on. The store is created as `memory.db` in the current directory.

```console
$ memoryd add tests/fixtures/notes | tail -1
added      work/style-guide.md  1 passage

$ memoryd search "How often is a failed card charge retried?" --limit 1
doc:work/retry-policy.md#0  Payment retry policy  2026-03-01 09:00
  # Payment retry policy

  Failed card charges are retried three times: after one minute, after ten minutes and after two hours. A decline with the code `DO_NOT_HONOR` is never retried, because the bank will not change its mind.

  The delay lives in `charge_backoff` in `billing/config.toml`. Raising the number of attempts above three needs a word with Tess first, since the processor charges us per attempt.

$ memoryd search "What is the capital of Mongolia?"
```

The last search prints nothing. The time of a document is that of its file, so yours will differ.

A conversation turn, a fact found in it, and what deleting the conversation does:

```console
$ echo '{"conversation": "standup-12", "role": "user", "text": "Mira lives in Quillhaven now.", "time": "2026-03-02T09:00:00Z"}' | memoryd import-chat -
added      standup-12  1 turn

$ memoryd relation declare lives_in state
lives_in  state

$ memoryd observe --subject Mira --relation lives_in --value "Port Ellery" --at 2024-05-01
1 fact stored
new entities: Mira

$ memoryd observe --subject Mira --relation lives_in --value Quillhaven --at 2026-03-02 --source turn:standup-12#0
1 fact stored

$ memoryd entity history Mira lives_in
entity:Mira  lives_in  Port Ellery  2024-05-01 to 2026-03-02  seen once  weight 1.00
  2024-05-01 00:00  no source

entity:Mira  lives_in  Quillhaven  since 2026-03-02  seen once  weight 1.00
  2026-03-02 00:00  turn:standup-12#0

$ memoryd delete standup-12
deleted 1 turn, 1 fact

$ memoryd entity neighbors Mira
entity:Mira  lives_in  Port Ellery  since 2024-05-01  seen once  weight 1.00
```

[docs/cli.md](docs/cli.md) has every command and the JSON output.

## Rust, Node.js and Python

The same task three times: store a turn, state a fact found in it, search, delete. Each program prints

```text
turn:standup-12#0 | Mira lives in Quillhaven now.
entity:Mira | Mira lives_in Quillhaven (2026-03-02)
[]
```

**Rust**, after `cargo add memoryd --git https://github.com/nicolaswehmeyer/memoryd`:

```rust
use memoryd::{Object, Observation, Options, Origin, Query, RelationSpec, Store, Timestamp, Turn};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open("memory.db", Options::default())?;
    let time: Timestamp = "2026-03-02T09:00:00Z".parse()?;
    let turn = Turn::new("user", "Mira lives in Quillhaven now.").time(time);
    let stored = store.put_turns("standup-12", &[turn])?;

    store.declare_relation(&RelationSpec::state("lives_in"))?;
    let source = Origin::Item(stored.references[0].clone());
    let fact = Observation::new("Mira", "lives_in", Object::value("Quillhaven"));
    store.observe(&[fact.at(time).source(source)])?;

    for hit in store.search(&Query::new("Where does Mira live?").budget(1200))? {
        println!("{} | {}", hit.reference, hit.text);
    }

    store.delete_source("standup-12")?; // and the fact found in it
    println!("{:?}", store.search(&Query::new("Where does Mira live?"))?);
    Ok(store.close()?)
}
```

**Node.js** 22 or later, [built from source](bindings/node/README.md#install-from-source):

```js
import { Store } from 'memoryd'

const store = await Store.open('memory.db')
const time = new Date('2026-03-02T09:00:00Z')
const turn = { role: 'user', text: 'Mira lives in Quillhaven now.', time }
const { references } = await store.putTurns('standup-12', [turn])

await store.declareRelation({ name: 'lives_in', kind: 'state' })
const object = { kind: 'value', value: 'Quillhaven' }
const source = { kind: 'item', reference: references[0] }
await store.observe([{ subject: 'Mira', relation: 'lives_in', object, at: time, source }])

for (const hit of await store.search({ text: 'Where does Mira live?', budget: 1200 })) {
  console.log(hit.reference, '|', hit.text)
}

await store.deleteSource('standup-12') // and the fact found in it
console.log(await store.search({ text: 'Where does Mira live?' }))
await store.close()
```

**Python** 3.11 or later, [built from source](bindings/python/README.md#install-from-source):

```python
from datetime import datetime, timezone

from memoryd import ItemOrigin, Observation, Query, RelationSpec, Store, Turn, ValueObject

with Store.open("memory.db") as store:
    time = datetime(2026, 3, 2, 9, tzinfo=timezone.utc)
    turn = Turn("user", "Mira lives in Quillhaven now.", time=time)
    stored = store.put_turns("standup-12", [turn])

    store.declare_relation(RelationSpec("lives_in", "state"))
    home = ValueObject("Quillhaven")
    source = ItemOrigin(stored.references[0])
    store.observe([Observation("Mira", "lives_in", home, at=time, source=source)])

    for hit in store.search(Query("Where does Mira live?", budget=1200)):
        print(hit.reference, "|", hit.text)

    store.delete_source("standup-12")  # and the fact found in it
    print(store.search(Query("Where does Mira live?")))
```

## MCP server

`memoryd mcp` serves a store to any client of the Model Context Protocol over stdin and stdout. For Claude Code:

```sh
claude mcp add --scope user --transport stdio memoryd -- memoryd --store /absolute/path/memory.db mcp
```

The agent gets the tools `memory_search`, `memory_open`, `memory_entity`, `memory_add`, `memory_observe` and
`memory_forget`. With `--read-only` after `mcp` it gets the first three.

[docs/mcp.md](docs/mcp.md#client-configuration) has the configuration for Claude Desktop, Codex CLI, Cursor and other
clients. These formats come from the documentation of the clients and have not been tried in them.

## How it works

Agent memory is built in two ways. One has a model extract facts when text is written and searches the facts. The other
keeps the raw text and searches that. memoryd keeps the raw text, and adds a graph of facts that the caller states. It
is local-first: the store is a file on your machine. In RAG terms it is the retrieval step over an agent's own history.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/data-model-dark.svg">
  <img src="assets/data-model.svg" width="800" alt="Data model. Documents are split into passages and conversations are made of turns; both are in the text index. An observation names the passage or turn it was found in. Observations add up to edges, which connect entities.">
</picture>

A relation is a *state*, where a newer fact ends the older one, or an *event*, where every fact counts and fades with a
half-life. The older fact is kept, so the graph can be asked what held at an earlier time.

A search has up to four channels, merged by reciprocal rank fusion:

1. Words: BM25 over FTS5, with stemming for ten languages. Identifiers such as `E0502` match as typed.
2. Vectors, if the caller supplied them: an exact scan by cosine similarity.
3. Graph: facts about the entities the query names, and the passages those facts were found in.
4. Recency: a weak preference for sources updated last.

The *evidence gate* then drops what does not contain enough of the query. Evidence is the share of the query's words a
passage has, where rare words weigh more. A search the agent asked for needs 0.15, context nobody asked for needs 0.75.
The gate compares words and does not understand the question.

The *budget* limits the text of all hits together, by default to 4000 characters. Every hit has a reference that `open`
takes to show what surrounds it.

*Deletion* removes the text, its index entries, its vectors and the facts found in it, and overwrites them in the file.
If another process is reading at that moment, the result says that the log still has the text, and `purge` empties it.
Copies made before with `backup` or `export` are not affected.

Several processes can use a store at the same time. Within one process, open it only through memoryd: a second copy of
SQLite in the same process [can corrupt it](docs/design.md#storage).

Stored text is untrusted. memoryd returns it as data with its origin; whoever puts it into a prompt has to label it.
[docs/design.md](docs/design.md) has the details, [docs/decisions.md](docs/decisions.md) the reasons.

## Benchmarks

Retrieval only: whether the search returns the text that holds the answer. No model reads the hits. All rows ran in the
same harness on the half of the questions that was not used for tuning. That half had been seen in trial runs of an
earlier version. The baseline is an FTS5 table of raw turns with the default tokenizer and `bm25()`.

**LongMemEval-S (cleaned)**, 233 questions:

| Search | Sessions | Evidence in 10 turns | nDCG@10 | Evidence in 4000 characters |
| --- | ---: | ---: | ---: | ---: |
| plain FTS5 (baseline) | 0.828 | 0.770 | 0.641 | 0.666 |
| memoryd: words, recency | 0.876 | 0.775 | 0.633 | 0.718 |
| … with static vectors | 0.884 | 0.794 | 0.647 | 0.732 |
| … with transformer vectors | 0.884 | 0.791 | 0.639 | 0.717 |
| static vectors alone | 0.910 | 0.810 | 0.631 | 0.757 |
| transformer vectors alone | 0.888 | 0.713 | 0.524 | 0.620 |

**LoCoMo**, 762 questions:

| Search | Sessions | Evidence in 10 turns | nDCG@10 | Evidence in 4000 characters |
| --- | ---: | ---: | ---: | ---: |
| plain FTS5 (baseline) | 0.686 | 0.486 | 0.357 | 0.486 |
| memoryd: words, recency | 0.782 | 0.606 | 0.472 | 0.606 |
| … with graph | 0.800 | 0.604 | 0.472 | 0.604 |
| … with static vectors | 0.776 | 0.601 | 0.467 | 0.601 |
| … with transformer vectors | 0.778 | 0.608 | 0.471 | 0.608 |
| static vectors alone | 0.500 | 0.247 | 0.165 | 0.247 |
| transformer vectors alone | 0.557 | 0.299 | 0.193 | 0.299 |

- *Sessions*: share of the questions for which all sessions with evidence are among the first five.
- *Evidence in 10 turns*, *in 4000 characters*: share of the evidence that comes back. *nDCG@10*: how early it comes, by
  turn.
- On LongMemEval the differences between memoryd and the baseline in evidence in 10 turns and in nDCG@10 are within the
  95% interval around zero.
- The graph has only one kind of fact here, who spoke in which session. LongMemEval names no speakers, so it has no such
  row. Neither benchmark says what stated facts are worth.

**Speed** on generated text, on an Apple M5 Ultra with 30 cores and 96 GiB. Query times are p50 / p95 / p99 in
milliseconds:

| Passages | System | Stored passages/s | File, MiB | Query of 3 words | Query of 20 words |
| --- | ---: | ---: | ---: | ---: | ---: |
| 10,000 | plain FTS5 | 37,277 | 15 | 2.84 / 4.25 / 4.68 | 10.80 / 14.87 / 16.13 |
| 10,000 | memoryd | 13,103 | 18 | 0.45 / 2.28 / 9.18 | 3.15 / 5.85 / 6.33 |
| 100,000 | plain FTS5 | 28,435 | 105 | 29.67 / 46.22 / 50.09 | 108.74 / 149.61 / 161.79 |
| 100,000 | memoryd | 11,027 | 127 | 3.96 / 23.33 / 64.33 | 28.19 / 58.86 / 66.09 |
| 1,000,000 | plain FTS5 | 24,531 | 979 | 307.02 / 478.89 / 516.85 | 1087.48 / 1490.57 / 1616.67 |
| 1,000,000 | memoryd | 10,324 | 1,204 | 34.74 / 169.08 / 329.91 | 196.53 / 244.88 / 259.65 |

memoryd stores more slowly than plain FTS5, and its files are larger. Its queries are faster partly because it drops
words that are in more than a quarter of the passages, while the baseline reads them.

To repeat the retrieval tables without vectors, from the root of the checkout:

```sh
cargo run --release -p memoryd-bench -- fetch longmemeval locomo
cargo run --release -p memoryd-bench -- run
```

[docs/benchmarks.md](docs/benchmarks.md) has the setup, every arm and question type, the tuning, and the commands for the
vectors and the speed.

## Where it is weak

- **Questions that share no words with the answer.** Search matches words. Preference questions of LongMemEval have the
  lowest nDCG@10 there, 0.299.
- **Questions that need several pieces.** For multi-hop questions of LoCoMo, a third of the evidence is among the first
  ten turns.
- **Saying "I don't know".** The default mode is lenient: one matching word can be enough. It returned something for
  every unanswerable question of both benchmarks. The mode for unasked context is strict and misses most of what the
  default finds. `min_evidence` sets a point in between.
- **Long turns.** On LongMemEval plain FTS5 puts evidence first slightly more often.
- **Common words in large stores.** With a million passages the slowest short queries take about ten times the median.
- **Evidence for other data.** Both benchmarks are English conversations. Search in documents and in other languages has
  only been checked on small invented texts.

## Status

Version 0.1.

- **Stable:** the library follows semantic versioning, [with a few rules](crates/memoryd/src/lib.rs) about new fields. A
  newer version upgrades a store when it opens it; an older one refuses a store from a newer version.
- **Experimental:** `Tuning`, `PassageSizes` and `ColumnWeights`, which hold the constants of splitting and ranking.
  They can change in any release.
- **Tested locally:** macOS on Apple silicon, and nothing else.
- **Tested by CI:** the library and the command line tool on Linux (x86_64, arm64), macOS (arm64) and Windows (x86_64);
  the bindings on Linux, macOS and Windows. The badge above has the current state.
- **Not included:** an approximate vector index, sync between devices, extraction of facts by a model, a server with
  authentication.

## Documentation

- [Command line](docs/cli.md), [MCP server](docs/mcp.md), [Node.js API](docs/node.md), [Python API](docs/python.md)
- Rust API: `cargo doc -p memoryd --no-deps --open`
- [Design](docs/design.md), [decisions](docs/decisions.md), [benchmarks](docs/benchmarks.md)
- [Changelog](CHANGELOG.md), [project page](https://nicolaswehmeyer.github.io/memoryd/)

## Contributing

[CONTRIBUTING.md](.github/CONTRIBUTING.md) has the commands and the rules. Report a vulnerability
[privately](.github/SECURITY.md).

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The benchmark datasets have licences of their own and
are not part of the repository; LoCoMo is limited to non-commercial use.
