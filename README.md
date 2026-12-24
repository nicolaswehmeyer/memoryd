<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.png">
  <img src="assets/logo/logo.png" alt="memoryd" width="315" height="58">
</picture>

[![CI](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-08665B)](#licence)

memoryd is long-term memory for AI agents in one local file: documents, conversations and a temporal knowledge graph,
searched together.

It is a memory layer you embed or run beside an agent: a Rust library, a command line tool with an MCP server, and
packages for Python and Node.js. It stores text word for word and calls no language model when it writes. On the LoCoMo
benchmark, a model that reads what memoryd returns with a small local embedding model answers 0.786 of the questions
correctly. With the memories of mem0 2.2.1 it answers 0.780. That is a tie: the 95% interval of the difference is −0.014
to +0.027.

| System | Correct answers, LoCoMo | Model calls to store it | Median search | What runs |
|---|---:|---:|---:|---|
| memoryd + bge-small (`33b8894`) | 0.786 (0.766 to 0.806) | 0 | 0.9 ms + embedding | the program and a small local embedding model |
| memoryd + bge-small + reranker (`ce62a62`) | 0.781 (0.760 to 0.801) | 0 | 88 ms + embedding | the program and two small local models |
| mem0 2.2.1 | 0.780 (0.760 to 0.800) | 5,882 | not compared | a language model and an embedding model, hosted by default |
| bm25s + bge-small, fused | 0.733 (0.711 to 0.755) | 0 | 4.4 ms | two libraries and an embedding model |
| memoryd, words only (`ce62a62`) | 0.727 (0.705 to 0.750) | 0 | 0.7 ms | the program |
| MemPalace 3.12.0 | 0.705 (0.682 to 0.728) | 0 | 8.3 ms | a Python package with an embedding model |
| LongMemory 2.1.6 + nomic-embed-text | 0.678 (0.655 to 0.701) | 0 | 33 ms | a Node.js package and an embedding server |
| Basic Memory 1.1.0 | 0.630 (0.606 to 0.653) | 0 | 19 ms | a Python package with an embedding model |
| plain FTS5 | 0.627 (0.602 to 0.651) | 0 | 0.4 ms | SQLite |
| qmd 2.9.0 | 0.480 (0.456 to 0.505) | 0 | 951 ms | a Node.js package with three local models |

All 1,540 answerable questions of LoCoMo. The same model (`gpt-4o-mini`) answers from the first 4,000 characters each
system returns, and the same judge decides; the 95% interval is in brackets. `33b8894` is the released code of memoryd.
The rows from `ce62a62`, one version earlier, were not repeated. *Model calls* are calls to a language model. The search
includes embedding the question except in the rows that say "+ embedding"; the times of mem0 are mostly those of a
hosted service. Where the comparison has two rows for a system, this is the better one. We made these measurements
ourselves, on a public benchmark. [docs/comparison.md](docs/comparison.md) has the setup of each system, all results,
where memoryd loses, and the commands to repeat them.

## Why memoryd

- **Writing needs no language model.** Systems that extract facts call one for what they store: for the ten
  conversations of LoCoMo, with 5,882 turns, mem0 made 5,882 calls with 53 million tokens, for 1.90 dollars. memoryd
  makes none, like the other systems in the table that keep the original text. The same input gives the same result
  every time.
- **Nothing is lost.** The original words are kept. Every fact in the graph can name the turn or passage it was found
  in, and an older fact stays in the history when a newer one replaces it.
- **It runs offline.** Search by words needs no model. The optional models for search by meaning and for reranking run
  on the CPU of the same machine.
- **Searches are fast.** With a million passages, a short question takes 35 ms by words and 48 ms with a vector, not
  counting the time to embed it. Plain full-text search with SQLite FTS5 takes 311 ms.
- **There is nothing to operate.** No server, no vector database, no queue. A store is one file, and several processes
  can use it at once.
- **Deleting removes the text**, its index entries, its vectors and the facts found in it, and overwrites them in the
  file.
- **The numbers can be repeated.** The harness, the adapters for the other systems and the results are in this
  repository.
- **The interfaces are familiar.** mem0, LangGraph, LangChain, LlamaIndex, the OpenAI Agents SDK and Anthropic's memory
  tool each have [one in the package](#coming-from-another-library).

## Quickstart

memoryd is not on crates.io, npm or PyPI yet. Binaries of the command line tool are attached to the
[releases](https://github.com/nicolaswehmeyer/memoryd/releases). To build it from source you need Rust 1.89 or later and
a C compiler:

```sh
git clone https://github.com/nicolaswehmeyer/memoryd
cd memoryd
cargo install --locked --path crates/memoryd-cli
```

Store the invented notes of the repository and a conversation, and ask. The store is `memory.db` in the current
directory.

```console
$ memoryd add tests/fixtures/notes | tail -1
added      work/style-guide.md  1 passage

$ cat > chat.jsonl <<'EOF'
{"conversation": "standup-12", "role": "user", "author": "Mira", "text": "I moved to Quillhaven last week.", "time": "2026-03-04T09:00:00Z"}
{"conversation": "standup-12", "role": "user", "author": "Olin", "text": "How was the move?", "time": "2026-03-04T09:01:00Z"}
{"conversation": "standup-12", "role": "user", "author": "Mira", "text": "Loud. The harbour starts at five.", "time": "2026-03-04T09:02:00Z"}
EOF

$ memoryd import-chat chat.jsonl
added      standup-12  3 turns

$ memoryd search "When did Mira move?" --kind turn --context
## Conversation, Wednesday, 2026-03-04
Mira: I moved to Quillhaven last week [2026-02-23 to 2026-03-03].
Olin: How was the move?
Mira: Loud. The harbour starts at five.

$ memoryd search "How often is a failed card charge retried?" --limit 1
doc:work/retry-policy.md#0  Payment retry policy  2026-03-01 09:00
  # Payment retry policy

  Failed card charges are retried three times: after one minute, after ten minutes and after two hours. A decline with the code `DO_NOT_HONOR` is never retried, because the bank will not change its mind.

  The delay lives in `charge_backoff` in `billing/config.toml`. Raising the number of attempts above three needs a word with Tess first, since the processor charges us per attempt.

$ memoryd delete standup-12
deleted 3 turns

$ memoryd search "What is the capital of Mongolia?"
```

The last command prints nothing, because no passage has enough of the question's words. In brackets are the days "last
week" means, counted from the day it was said.

By default a search matches words: "Where does Mira live now?" does not find "I moved to Quillhaven". A build with
`--features models` also searches by meaning. It downloads a model of 35 MB once, when you ask for it:

```sh
cargo install --locked --path crates/memoryd-cli --features models
memoryd models download english
memoryd embed
```

[docs/cli.md](docs/cli.md) has every command.

## In your code

Store a turn, get the text for a prompt, delete the conversation:

```python
from datetime import datetime, timezone

from memoryd import Store, Turn

with Store.open("memory.db") as store:
    said = datetime(2026, 3, 4, 9, tzinfo=timezone.utc)
    turn = Turn("user", "I moved to Quillhaven last week.", author="Mira", time=said)
    store.put_turns("standup-12", [turn])

    print(store.context("When did Mira move?").text)

    store.delete_source("standup-12")
    print(store.search("When did Mira move?"))
```

It prints:

```text
## Conversation, Wednesday, 2026-03-04
Mira: I moved to Quillhaven last week [2026-02-23 to 2026-03-03].
[]
```

<details><summary>The same in Rust</summary>

After `cargo add memoryd --git https://github.com/nicolaswehmeyer/memoryd`:

```rust
use memoryd::{Options, Store, Timestamp, Turn};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open("memory.db", Options::default())?;
    let said: Timestamp = "2026-03-04T09:00:00Z".parse()?;
    let turn = Turn::new("user", "I moved to Quillhaven last week.")
        .author("Mira")
        .time(said);
    store.put_turns("standup-12", &[turn])?;

    println!("{}", store.context("When did Mira move?")?.text);

    store.delete_source("standup-12")?;
    println!("{:?}", store.search("When did Mira move?")?);
    Ok(store.close()?)
}
```

</details>

<details><summary>The same in Node.js</summary>

```js
import { Store } from 'memoryd'

const store = await Store.open('memory.db')
const time = new Date('2026-03-04T09:00:00Z')
const turn = { role: 'user', text: 'I moved to Quillhaven last week.', author: 'Mira', time }
await store.putTurns('standup-12', [turn])

console.log((await store.context({ text: 'When did Mira move?' })).text)

await store.deleteSource('standup-12')
console.log(await store.search({ text: 'When did Mira move?' }))
await store.close()
```

</details>

Code written for mem0 keeps its calls:

```python
from memoryd.compat.mem0 import Memory  # was: from mem0 import Memory

m = Memory("mem0.db")
m.add("I love climbing and chess.", user_id="noor")
for result in m.search("Does Noor play chess?", filters={"user_id": "noor"})["results"]:
    print(result["memory"])
m.close()
```

Until the packages are published, build them from source: [Python](bindings/python/README.md#install-from-source) 3.11
or later, [Node.js](bindings/node/README.md#install-from-source) 22 or later. To search by meaning from the library,
pass an [embedding model of your own](docs/python.md#vectors-1); a reranker works the same way.

## MCP memory server

`memoryd mcp` gives a store to any client of the Model Context Protocol, over stdin and stdout. For Claude Code:

```sh
claude mcp add --scope user --transport stdio memoryd -- memoryd --store /absolute/path/memory.db mcp
```

The agent can then search, open, add, state facts and forget. With `--read-only` after `mcp` it can only read.
[docs/mcp.md](docs/mcp.md#client-configuration) has the configuration for Claude Desktop, Codex CLI, Cursor and others.
The formats come from the documentation of these clients and have not been tried in them.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/search-dark.svg">
  <img src="assets/search.svg" width="800" alt="A search. The question goes to words, vectors and the graph, which find passages; dates, speakers and recency express a preference. Fusion adds the scores, neighbours brings in the turns beside a hit, evidence drops what has too little of the question, an optional reranker orders the best, the budget cuts to a number of characters, and the result is a list of hits or one text for a prompt.">
</picture>

- **Hybrid search.** Words (BM25 with stemming for ten languages), vectors if there are any, and the graph each find
  passages. A weighted sum of their scores merges them. A time or a speaker named in the question and recent sources get
  a preference.
- **Neighbours.** An answer such as "Loud." shares no word with a question about it. The turns beside a hit are returned
  with it.
- **Evidence and confidence.** Evidence is the share of the question's words a passage has, where rare words weigh more.
  A hit with too little is dropped; hits found by vectors are always kept when an agent asks. The confidence estimates
  how likely a hit holds the answer.
- **Budget and context.** Hits are packed into a number of characters, 4,000 by default. `context` writes them as one
  text for a prompt, by conversation and day, with speakers and resolved dates.
- **A temporal knowledge graph.** The caller states facts. A *state* ends when a newer fact arrives, an *event* fades
  with a half-life, and the graph can be asked what held at an earlier time.

Stored text is untrusted. memoryd returns it as data with its origin; whoever puts it into a prompt has to label it.
Within one process, open a store only through memoryd: a second copy of SQLite [can corrupt it](docs/design.md#storage).
[docs/design.md](docs/design.md) has the details, [docs/decisions.md](docs/decisions.md) the reasons.

## Privacy and local operation

- **What leaves the machine:** nothing. The library, the packages and the default command line tool have no network code
  and no telemetry. A build with the feature `models` uses the network in one command, `models download`. What a search
  returns goes to the model your agent uses, and texts go to an embedding service if you connect one; both are your
  choice.
- **Where data lives:** in one file, which on Unix only its owner can read. On Windows it has the permissions of its
  folder. memoryd does not encrypt it; use the encryption of the disk.
- **Separation:** one file for each tenant. Nothing is shared between two files, and deleting a tenant is deleting a
  file.
- **Deletion:** `delete` removes a document, a conversation or a single turn with everything derived from it. If another
  process is reading at that moment, it reports that the log still has the text, and `purge` empties the log. Earlier
  copies made with `backup` or `export` are not touched.
- **Redaction:** common formats of keys and tokens are replaced before storing. Names and other personal data are not; a
  function of yours can do that.
- **Export and provenance:** everything can be exported as JSON Lines. Each passage, turn and fact has its time, and a
  fact can name its source.

This helps with data residency, with on-premises and air-gapped installations, with requests to erase personal data, and
with keeping personal data away from model providers when memories are written. These are technical means. Whether a
system meets a law depends on the whole of it.

## Use cases

[docs/use-cases.md](docs/use-cases.md) has a short example for each:

- project memory for a coding agent, through MCP
- a personal assistant that remembers conversations on the device
- a support assistant with one store for each customer, and deletion on request
- an internal knowledge assistant on-premises or without any network
- a store for LangGraph, or the interface of mem0, without a server
- edge and offline devices
- research notes in which every fact names its source

## Benchmarks

**Finding the evidence.** The share of the marked evidence a search returns, on the half of the questions that was not
used for tuning. The hybrid is `bm25s` and `bge-small-en-v1.5`, merged by reciprocal rank fusion. memoryd is `33b8894`.

| Benchmark | Search | Sessions | 10 turns | nDCG@10 | 4,000 characters |
| --- | --- | ---: | ---: | ---: | ---: |
| LoCoMo, 762 questions | plain FTS5 | 0.685 | 0.486 | 0.357 | 0.594 |
|  | bm25s + bge-small, fused | 0.750 | 0.616 | 0.470 | 0.765 |
|  | memoryd, words only | 0.785 | 0.692 | 0.559 | 0.773 |
|  | memoryd + bge-small | 0.808 | 0.763 | 0.596 | 0.852 |
|  | memoryd + bge-small + reranker | 0.805 | 0.755 | 0.626 | 0.837 |
| LongMemEval-S, 233 questions | plain FTS5 | 0.828 | 0.769 | 0.641 | 0.662 |
|  | bm25s + bge-small, fused | 0.931 | 0.859 | 0.663 | 0.676 |
|  | memoryd, words only | 0.871 | 0.826 | 0.686 | 0.778 |
|  | memoryd + bge-small | 0.940 | 0.866 | 0.707 | 0.822 |
|  | memoryd + bge-small + reranker | 0.923 | 0.908 | 0.750 | 0.841 |

*Sessions*: all sessions with evidence are among the first five. *10 turns* and *4,000 characters*: share of the
evidence in them. *nDCG@10*: how early it comes. With words only, memoryd is behind the hybrid on LongMemEval in
*sessions* and *10 turns*. With vectors these two are a tie there. The test halves have been read three times; the
[comparison](docs/comparison.md#the-test-halves-were-read-three-times) says when and why.

**Answers.** On LoCoMo a stricter judge gives 0.607 for memoryd with bge-small and 0.610 for mem0, again a tie. The
settings of memoryd were chosen on half of these questions; there it is 0.019 behind mem0, and on the other half 0.033
ahead. On a sample of 98 questions of LongMemEval memoryd has 0.704 with words only, 0.755 with bge-small and 0.806 with
the reranker (all `ce62a62`), and mem0 has 0.776. None of these differences to mem0 is significant. LongMemory and Basic
Memory ran on 150 of the 500 histories of LongMemEval, qmd on none. Graphiti and Letta were not measured.

**Speed** with a million passages of generated text, for a question of three words, on an Apple M5 Ultra with 30 cores
and 96 GiB. The time to embed the question is not included.

| System | Median, ms | p95, ms |
| --- | ---: | ---: |
| plain FTS5 | 311 | 479 |
| memoryd, words only | 34.7 | 167 |
| memoryd with a vector | 47.9 | 182 |
| memoryd with a vector and the reranker | 255 | 358 |

Plain FTS5 stores more than twice as fast: 24,300 passages per second against 10,300 for documents and 9,100 for
conversations. Its file is smaller, 979 MiB against 1,204, and it searches faster in the small stores of the two
benchmarks. [docs/benchmarks.md](docs/benchmarks.md) has other sizes, the metrics and the tuning,
[docs/comparison.md](docs/comparison.md) every system and question type.

## Where it is weak

- **Without vectors** it is behind: 0.727 on LoCoMo (`ce62a62`), significantly less than mem0. A question that shares no
  word with the answer finds nothing.
- **Questions that assume something false.** A reader should refuse the adversarial questions of LoCoMo. It did so for
  0.321 of them with memoryd and for 0.496 with mem0. Preferring the speaker a question names did not change that, and
  what `min_confidence` does to the answers is not measured.
- **Dates and open questions about a person.** mem0 writes resolved dates and names into its memories. It has 0.813 on
  temporal questions against 0.801, and 0.521 on open-domain ones against 0.438.
- **Turns that do not say what they are about.** memoryd does not rewrite what it stores, so "she" stays "she".
- **Evidence.** Two benchmarks, both English conversations. Search in documents and other languages has only been
  checked on small invented texts. Version 0.1 is new and has no record in production.

## Status

- **Stability:** the library follows semantic versioning, [with a few rules](crates/memoryd/src/lib.rs) about new
  fields. `Tuning`, `PassageSizes` and `ColumnWeights` are experimental and can change in any release. A newer version
  upgrades a store when it opens it; an older one then refuses it.
- **Platforms:** CI tests the library and the command line tool on Linux (x86_64, arm64), macOS (arm64) and Windows
  (x86_64), and the packages for Python and Node.js on Linux, macOS and Windows. The badge above has the current state.
- **Not included:** extraction of facts by a model, an approximate vector index, sync between devices, a server with
  authentication, a hosted service.

## Coming from another library

| From | In memoryd |
|---|---|
| mem0, open source | `memoryd.compat.mem0`, in Node.js `memoryd/compat/mem0` |
| LangGraph, LangMem | a `BaseStore` |
| LangChain | a retriever and a chat history |
| LlamaIndex | a retriever |
| OpenAI Agents SDK | a session |
| Anthropic's memory tool | the handler, in Python and Node.js |

The methods and the shapes of their results are the same and are tested against the originals. The behaviour differs
where the original calls a model: memoryd stores the messages themselves unless you pass an extractor of your own.
[docs/migrating.md](docs/migrating.md) lists every difference, with tables for Zep, Graphiti, Letta and the MCP
reference server.

## Documentation

- [Use cases](docs/use-cases.md), [command line](docs/cli.md), [MCP server](docs/mcp.md), [Python](docs/python.md),
  [Node.js](docs/node.md), Rust: `cargo doc -p memoryd --no-deps --open`
- [Migration](docs/migrating.md), [comparison](docs/comparison.md), [benchmarks](docs/benchmarks.md)
- [Design](docs/design.md), [decisions](docs/decisions.md), [changelog](CHANGELOG.md), [project
  page](https://nicolaswehmeyer.github.io/memoryd/)

## Contributing

[CONTRIBUTING.md](.github/CONTRIBUTING.md) has the commands and the rules. Report a vulnerability
[privately](.github/SECURITY.md).

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The benchmark datasets have licences of their own and are
not part of the repository; LoCoMo is limited to non-commercial use.
