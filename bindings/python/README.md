# memoryd for Python

Long-term memory for AI agents in one local file. A store keeps documents, conversations and a temporal knowledge graph
and searches them together. Text is stored word for word, apart from keys and tokens, which are replaced, and nothing
calls a model. A search returns nothing when no item contains enough of the query's words. The default threshold is
lenient: one matching word can be enough, see the [limitations](https://github.com/nicolaswehmeyer/memoryd#limitations).

This package is a typed mirror of the Rust library `memoryd`. It needs CPython 3.11 or later and has no dependencies.

## Install from source

You need a Rust toolchain (1.89 or later), a C compiler and [uv](https://docs.astral.sh/uv/). In this folder:

```sh
uv venv --python 3.14
uv pip install --group dev
uv run --no-sync maturin develop --release
uv run --no-sync pytest
```

`uv run --no-sync maturin build --release --out dist` writes a wheel that works with every CPython from 3.11 on, except
the free-threaded builds.

## Quickstart

```python
from datetime import datetime, timezone

from memoryd import Document, ItemOrigin, Observation, Query, RelationSpec, Store, Turn, ValueObject

with Store.open("memory.db") as store:
    store.put_document(
        Document(
            "notes/retries.md",
            "# Retries\n\nPayments are retried three times with a growing delay.",
            title="Retry policy",
        )
    )
    stored = store.put_turns(
        "standup-12",
        [Turn("user", "Mira lives in Quillhaven now.", time=datetime(2026, 3, 2, 9, tzinfo=timezone.utc))],
    )

    # Facts are stated by the caller and point back to where they were found.
    store.declare_relation(RelationSpec("lives_in", "state"))
    store.observe(
        [
            Observation(
                "Mira",
                "lives_in",
                ValueObject("Quillhaven"),
                at=datetime(2026, 3, 2, 9, tzinfo=timezone.utc),
                source=ItemOrigin(stored.references[0]),
            )
        ]
    )

    for hit in store.search(Query("How often do we retry payments?", budget=1200)):
        print(hit.reference, "|", hit.title, "|", hit.text.splitlines()[-1])
    for hit in store.search(Query("Where does Mira live?")):
        print(hit.reference, "|", hit.text)

    # Deleting a source also deletes the facts found in it.
    print(store.delete_source("standup-12"))
    print(store.search(Query("Where does Mira live?")))
```

It prints:

```text
doc:notes/retries.md#0 | Retry policy | Payments are retried three times with a growing delay.
turn:standup-12#0 | Mira lives in Quillhaven now.
entity:Mira | Mira lives_in Quillhaven (2026-03-02)
Deleted(passages=1, turns=1, vectors=0, hints=0, observations=1, entities=1, purged=True)
[]
```

`store.context(question)` returns the hits as one text for a prompt, with speakers and dates, within a budget.

A search matches words. It also finds what means the same when you bring an embedding model: `store.embed_pending` gives
everything a vector, and a query takes one as `Query.vector`. The package has no model and calls none on its own.

An `EmbeddingWorker` does that in the background, so that storing text never waits for the model. The separate package
[memoryd-models](https://github.com/nicolaswehmeyer/memoryd/tree/main/bindings/python-models) has small models that run
on the same machine:

```python
from memoryd import EmbeddingWorker, Query, Store
from memoryd_models import LocalEmbedder, download

download("multilingual")
model = LocalEmbedder("multilingual")
with Store.open("memory.db") as store, EmbeddingWorker.start(store, model):
    question = "Where does Mira live?"
    hits = store.search(Query(question, vector=model.embed_query(question)))
```

`Federation({"shared": shared, "private": private})` searches several open stores as one. A `Hint` is text that helps to
find an item and is never part of a hit. A `Turn` can have a `key` of yours, under which it is found and replaced.

Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to label it
as such.

## Coming from another library

The package has the interfaces of mem0, of LangGraph, LangChain, LlamaIndex and the OpenAI Agents SDK, and of
Anthropic's memory tool: [docs/migrating.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/migrating.md).
Their frameworks are optional extras. The tests against them need the packages of the dependency group `integrations`:

```sh
uv pip install --group dev --group integrations
```

The complete reference is in [docs/python.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/python.md).

## Licence

MIT or Apache-2.0, at your option. `THIRD-PARTY-NOTICES` has the licences of what is compiled into the package.
