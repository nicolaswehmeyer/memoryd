<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo/logo-dark.png">
  <img src="assets/logo/logo.png" alt="memoryd" width="315" height="58">
</picture>

[![CI](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/nicolaswehmeyer/memoryd/actions/workflows/ci.yml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-08665B)](#licence)

memoryd is long-term memory for AI agents in one local file: documents, conversations and a temporal knowledge graph,
searched together.

[Quickstart](#quickstart) · [Python](bindings/python/README.md) · [Node.js](bindings/node/README.md) ·
[MCP](#mcp-memory-server) · [Comparison](docs/comparison.md) · [Use cases](docs/use-cases.md)

It is a memory layer you embed or run beside an agent: a Rust library, a command line tool with an MCP server, and
packages for Python and Node.js. It stores text word for word, except for keys and tokens, which it replaces, and calls
no language model when it writes. Content can be in several languages at once; words alone do not cross them, so then
use the [multilingual model](#languages). On the LoCoMo benchmark, a model that reads what memoryd returns with a small
local embedding model reaches an accuracy of 0.786. Reading the memories of mem0 2.2.1, the same model reaches 0.780.
That is a tie: the 95% interval of the difference is −0.014 to +0.027.

| System | Accuracy on LoCoMo | Model calls to store | Median search |
|---|---:|---:|---:|
| memoryd + bge-small | 0.786 (0.766 to 0.806) | 0 | 0.9 + 15.3 = 16.2 ms, CPU |
| memoryd + bge-small + reranker | 0.781 (0.760 to 0.801) | 0 | 88.4 + 15.3 = 103.7 ms, CPU |
| mem0 2.2.1 | 0.780 (0.760 to 0.800) | 5,882 | not compared |
| bm25s + bge-small, fused | 0.733 (0.711 to 0.755) | 0 | 4.4 ms, GPU |
| memoryd, words only | 0.727 (0.705 to 0.750) | 0 | 0.7 ms |
| MemPalace 3.12.0 | 0.705 (0.682 to 0.728) | 0 | 8.3 ms |
| LongMemory 2.1.6 + nomic-embed-text | 0.678 (0.655 to 0.701) | 0 | 32.7 ms, GPU |
| Basic Memory 1.1.0 | 0.630 (0.606 to 0.653) | 0 | 19.4 ms |
| plain FTS5 | 0.627 (0.602 to 0.651) | 0 | 0.4 ms |
| qmd 2.9.0 | 0.480 (0.456 to 0.505) | 0 | 950.6 ms, GPU |

- **Accuracy** is the share of the 1,540 answerable questions that were answered correctly, as a decimal: 0.786 is
  78.6%. The 95% interval is in brackets. The same model (`gpt-4o-mini`) answers from the first 4,000 characters each
  system returns, and the same judge decides. Where the comparison has two rows for a system, this is the better one.
- **Model calls** are calls to a language model. mem0 ran with `gpt-6-luna`, because its default model has been retired,
  and the date was written in front of its messages, because its open-source version accepts none.
- **Median search** includes embedding the question. For memoryd the search and the embedding were measured apart and
  are added; the embedding took 15.3 ms on one CPU thread. *CPU* and *GPU* say where the embedding model ran; for
  MemPalace and Basic Memory this was not recorded. The times of mem0 are mostly those of a hosted service.
- **Versions.** The first row is version 0.1.0 (`96b82c0`), and so are the times of memoryd in this table. The
  accuracies of its other two rows are from shortly before (`4906079`). For version 0.2 the answers were not measured
  again: in English it [finds the same](docs/benchmarks.md#version-02) when it is asked.
- **Models.** memoryd was measured with the full-precision bge-small. The command line tool downloads an 8-bit version,
  with which 4,000 characters held 0.792 of the evidence on LoCoMo instead of 0.801, in [a test with an earlier
  search](docs/decisions.md#models-of-the-command-line-tool).

We made these measurements ourselves, on a public benchmark. [docs/comparison.md](docs/comparison.md) describes the
setup of each system, all results, where memoryd loses, and the commands to repeat them.

## Why memoryd

- **Writing needs no language model.** Systems that extract facts call one for what they store: for the ten
  conversations of LoCoMo, with 5,882 turns, mem0 made 5,882 calls with 53 million tokens, for $1.90. memoryd makes
  none, like the other systems in the table that keep the original text. The same input gives the same result every
  time.
- **The original words are kept**, apart from redacted secrets. Every fact in the graph can name the turn or passage it
  was found in, and an older fact stays in the history when a newer one replaces it.
- **It runs offline.** Keyword (BM25) search, "by words" in these documents, needs no model. The optional models for
  semantic (vector) search, "by meaning", and for reranking run on the CPU of the same machine.
- **Keyword search stays fast in large stores.** With a million passages, a question of three words takes 11.9 ms, and
  307 ms with plain SQLite FTS5 (medians). Semantic search adds the time to embed the question: together 40.6 ms.
- **There is nothing to operate.** No server, no vector database, no queue. A store is one file, and several processes
  can use it at once.
- **Deleting removes the text**, its index entries, its vectors and the facts found in it, and overwrites them in the
  file.
- **The numbers can be repeated.** The harness, the adapters for the other systems and the results are in this
  repository.
- **The interfaces are familiar.** The packages include adapters for mem0, LangGraph, LangChain, LlamaIndex, the OpenAI
  Agents SDK and Anthropic's memory tool.

## Quickstart

memoryd is not on crates.io, npm or PyPI yet. The [releases](https://github.com/nicolaswehmeyer/memoryd/releases) have
binaries of the command line tool. They search by words only; search by meaning needs a build from source with
`--features models`. To build from source you need Rust 1.89 or later and a C compiler:

```sh
git clone https://github.com/nicolaswehmeyer/memoryd
cd memoryd
cargo install --locked --path crates/memoryd-cli
```

Add the repository's sample notes and a conversation, then search. The store is `memory.db` in the current directory.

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

The last command prints nothing, because no passage has enough of the question's words. The bracketed dates are what
"last week" resolves to, counted from the day it was said. The time of a document is that of its file, so yours will
differ from the one shown.

Notes can be in any language, and in several in one store, without a setting:

```console
$ echo '{"conversation": "chat", "role": "user", "text": "Der Mietvertrag läuft bis September."}' | memoryd import-chat -
added      chat  1 turn

$ memoryd search "Vertrag für die Miete" --context | tail -1
user: Der Mietvertrag läuft bis September.
```

By default a search matches words: "Where does Mira live now?" does not find "I moved to Quillhaven". A build with
`--features models` also searches by meaning. One command gets a small model for a hundred languages, 164 MB, and is the
only one that uses the network. From then on new stores have vectors without a further option:

```sh
cargo install --locked --path crates/memoryd-cli --features models
memoryd models download
```

See [docs/cli.md](docs/cli.md) for every command.

## Languages

memoryd tells the language of every passage by itself. In Danish, Dutch, English, French, German, Italian, Norwegian,
Portuguese, Spanish and Swedish a question finds a word in all its forms, and in German, Dutch and the Scandinavian ones
also inside a compound. In other languages it finds words as they are written, and long ones with another ending too.

Words do not answer a German question from an English note. On 24 invented notes in English, German and Spanish in one
store, this share of the questions has its answer among the first five hits:

| | same language, other words | another language, no word in common | search, ms |
|---|---:|---:|---:|
| words | 0.29 | 0.00 | 0.2 |
| words, the question also asked in the other languages | 1.00 | 1.00 | 0.7 |
| words and the multilingual model `compact` | 1.00 | 1.00 | 1.2 |

- **With several languages, use the multilingual model.** For context that nobody asked for, the strict search hardly
  crosses languages with it: 2 of the 14 questions.
- **Without a model, ask in several languages.** A search takes up to seven further phrasings of a question: `phrasings`
  in the packages and in the MCP server, which tells the agent to translate, and `--phrasing` on the command line.

The 21 questions were written for these few notes, and the phrasings by somebody who knew them. So the numbers show what
is possible, and not how often it works. [All of them](docs/decisions.md#content-in-several-languages).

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

Code written for mem0 only changes its import:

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
pass an [embedding model of your own](docs/python.md#vectors-1), or one of the local models of
[memoryd-models](crates/memoryd-models/README.md), which is optional and has packages for both languages. A worker gives
new text its vectors in the background; a reranker works like an embedder.

A Rust program that embeds the crate `memoryd-models` says in one line that the memory of a model goes back to the
system when it is let go; otherwise most of it stays with the process on macOS. The packages and the command line tool
do so by themselves, and [its README](crates/memoryd-models/README.md#memory) has what that means for the rest of the
program:

```rust
#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;
```

## MCP memory server

`memoryd mcp` gives a store to any client of the Model Context Protocol, over stdin and stdout. For Claude Code:

```sh
claude mcp add --scope user --transport stdio memoryd -- memoryd --store /absolute/path/memory.db mcp
```

The agent can then search, open and add text, look up entities, state facts, and forget. With `--read-only` after `mcp`
it can only read. The [configuration for Claude Desktop, Codex CLI, Cursor and others](docs/mcp.md#client-configuration)
follows the documentation of these clients and has not been tried in them.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/search-dark.svg"> <img src="assets/search.svg" width="800"
  alt="A search. The question goes to words, vectors and the graph, which find passages; dates, speakers and recency
  express a preference. Fusion adds the scores, neighbours brings in the turns beside a hit, evidence drops what has too
  little of the question, an optional reranker orders the best, the budget cuts to a number of characters, and the
  result is a list of hits or one text for a prompt.">
</picture>

- **Hybrid search.** Words (BM25 with stemming for ten languages), vectors if there are any, and the graph each find
  passages. A weighted sum of their scores merges them. Passages from a time or a speaker named in the question, and
  recent sources, are ranked higher.
- **Hints.** Words of your own, or of a model you ask, by which an item is found and which are never shown.
- **Typeahead.** A second kind of search for a field somebody types into, with an index a store has on request.
- **Neighbours.** An answer such as "Loud." shares no word with a question about it. The turns beside a hit are returned
  with it.
- **Evidence and confidence.** Evidence is the share of the question's words a passage has, where rare words weigh more.
  A hit with too little is dropped; in the default mode, hits found by vectors are always kept. The confidence estimates
  how likely a hit is to hold the answer.
- **Budget and context.** Hits are packed into a number of characters, 4,000 by default. `context` writes them as one
  text for a prompt, by conversation and day, with speakers and resolved dates.
- **A temporal knowledge graph.** The caller states facts. A *state* ends when a newer fact arrives, an *event* fades
  with a half-life, and the graph can be asked what held at an earlier time.

Stored text is untrusted. memoryd returns it as data with its origin; whoever puts it into a prompt has to label it.
Within one process, open a store only through memoryd: a second copy of SQLite [can corrupt it](docs/design.md#storage).
The details are in [docs/design.md](docs/design.md), the reasons in [docs/decisions.md](docs/decisions.md).

## Privacy and local operation

- **Network:** memoryd sends nothing. The library, the packages and the default command line tool have no network code
  and no telemetry. A build with the feature `models` uses the network in one command, `models download`, which fetches
  the files of a model from huggingface.co and the hosts it redirects to. What a search returns goes to the model your
  agent uses, and texts go to an embedding service if you connect one; both are your choice. The optional packages with
  the local models can download them too, when their `download` is called.
- **Where data lives:** in one file, which on Unix only its owner can read. On Windows it has the permissions of its
  folder. memoryd does not encrypt it; use the encryption of the disk.
- **Separation:** one file for each tenant. Nothing is shared between two files, and deleting a tenant is deleting a
  file. Several files can be searched together. By default the order of a store's hits among each other, and their
  evidence and confidence, do not depend on the other files; how many of them fit within limit, budget and `recent`
  does. With shared statistics their order tells how common a word is in the others.
- **Deletion:** `delete` removes a document, a conversation or a single turn with everything derived from it. If another
  process is reading at that moment, it reports that the log still has the text, and `purge` empties the log. Earlier
  copies made with `backup` or `export` are not touched.
- **Redaction:** common formats of keys and tokens are replaced before storing. Names and other personal data are not; a
  function of yours can do that.
- **Export and provenance:** everything can be exported as JSON Lines, to a file only its owner can read (on Unix). Each
  passage, turn and fact has its time, and a fact can name its source.

This helps with data residency, with on-premises and air-gapped installations, with requests to erase personal data, and
with keeping personal data away from model providers when memories are written. These are technical measures; whether a
deployment complies with a law depends on the whole system.

## Use cases

Project memory for a coding agent, a personal assistant on the device, a support assistant with one store for each
customer, an internal knowledge assistant without a network, a store for LangGraph, offline devices, and research notes
in which every fact names its source: [docs/use-cases.md](docs/use-cases.md) has a short example for each.

## Benchmarks

**Finding the evidence.** The share of the marked evidence in the first 4,000 characters a search returns, on the half
of the questions that was not used for tuning:

| Search | LoCoMo, 762 questions | LongMemEval-S, 233 questions |
| --- | ---: | ---: |
| memoryd + bge-small | 0.852 | 0.822 |
| bm25s + bge-small, fused | 0.765 | 0.676 |

On LongMemEval the measure matters: among the first ten turns the two are tied (0.866 and 0.859), and with words only
memoryd finds less there than the fused search (0.826). The [comparison](docs/comparison.md) has every system and
measure. The test halves were [evaluated three times](docs/comparison.md#the-test-halves-were-evaluated-three-times).

**Answers.** On LoCoMo a stricter judge gives 0.607 for memoryd with bge-small and 0.610 for mem0, again a tie. The
settings of memoryd were chosen on half of these questions; there it is 0.019 behind mem0, and on the other half 0.033
ahead. On a sample of 98 questions of LongMemEval memoryd (`4906079`) reaches 0.704 with words only, 0.755 with
bge-small and 0.806 with the reranker, and mem0 reaches 0.776. On this sample no difference from mem0 is significant.
LongMemory and Basic Memory ran on 150 of the 500 histories of LongMemEval, qmd on none. Graphiti and Letta were not
measured.

**Speed** of version 0.2 with a million passages of generated text, for a question of three words, on an Apple M5 Ultra
with 30 cores and 96 GiB:

| Search | Median, ms | p95, ms | Median with the question embedded, ms |
| --- | ---: | ---: | ---: |
| plain FTS5 | 307 | 474 | no model |
| memoryd, words only | 11.9 | 59.4 | no model |
| memoryd with a vector | 25.3 | 72.7 | 40.6 |
| memoryd with a vector and the reranker | 218 | 247 | 233 |

The last column adds the 15.3 ms bge-small takes for a question on the CPU. Plain FTS5 stores more than twice as fast:
24,900 passages per second against 11,800 for documents and 10,300 for conversations, both without vectors. On the CPU,
bge-small embeds 213 passages per second. The file of FTS5 is smaller: 979 MiB against 1,209, or 3,171 with vectors. In
the small stores of the two benchmarks FTS5 also searches faster. See [docs/benchmarks.md](docs/benchmarks.md) for other
sizes, the metrics and the tuning.

## Limitations

- **Without vectors** it is behind: 0.727 on LoCoMo (`4906079`), significantly less than mem0. A question that shares no
  word with the stored text finds nothing.
- **With vectors on the CPU**, most of the time goes into the model: about 28 s to embed the 5,882 turns of LoCoMo and
  15.3 ms for a question. The fused baseline with its model on the GPU and MemPalace answer a search sooner.
- **Questions that assume something false.** The answering model should decline the adversarial questions of LoCoMo. It
  declined 0.321 of them with memoryd and 0.496 with mem0. Preferring the speaker a question names did not change that,
  and the effect of `min_confidence` on the answers was not measured.
- **Dates and open questions about a person.** mem0 writes resolved dates and names into its memories. It reaches 0.813
  on temporal questions against 0.801, and 0.521 on open-domain ones against 0.438.
- **Turns that do not say what they are about.** memoryd does not rewrite what it stores, so "she" stays "she".
- **Scope of the measurements.** Two benchmarks, both English conversations. Search in documents and other languages has
  only been checked on small invented texts: 110 questions in [German, Spanish and
  French](docs/benchmarks.md#version-02). memoryd is new, and version 0.2 has not been used in production.

## Status

- **Stability:** the library follows semantic versioning, [with a few rules](crates/memoryd/src/lib.rs) about new
  fields. `Tuning`, `PassageSizes` and `ColumnWeights` are experimental and can change in any release. A newer version
  upgrades a store when it opens it; an older one then refuses it.
- **Platforms:** CI tests the library and the command line tool on Linux (x86_64, arm64), macOS (arm64) and Windows
  (x86_64), and the packages for Python and Node.js on Linux, macOS and Windows. The badge above has the current state.
- **Not included:** extraction of facts by a model, an approximate vector index, sync between devices, a server with
  authentication, a hosted service.

## Coming from another library

The adapters have the methods and result shapes of the originals and are tested against them. They behave differently
where the original calls a model. [docs/migrating.md](docs/migrating.md) lists every difference, with tables for Zep,
Graphiti, Letta and the MCP reference server.

## Documentation

- [Use cases](docs/use-cases.md), [command line](docs/cli.md), [MCP server](docs/mcp.md), [Python](docs/python.md),
  [Node.js](docs/node.md), Rust: `cargo doc -p memoryd --no-deps --open`
- [Local models](crates/memoryd-models/README.md) as a crate and as packages
- [Migration](docs/migrating.md), [comparison](docs/comparison.md), [benchmarks](docs/benchmarks.md)
- [Design](docs/design.md), [decisions](docs/decisions.md), [changelog](CHANGELOG.md), [project
  page](https://nicolaswehmeyer.github.io/memoryd/)

## Contributing

[CONTRIBUTING.md](.github/CONTRIBUTING.md) has the commands and the rules. Report a vulnerability
[privately](.github/SECURITY.md).

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. The benchmark datasets have licences of
their own, and LoCoMo is limited to non-commercial use. The repository contains no text of them; the harness downloads
them.
