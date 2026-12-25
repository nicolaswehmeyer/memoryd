# Local models for memoryd

Small models that run on the CPU of the same machine: `LocalEmbedder` turns text into vectors and `LocalReranker` says
how well a passage answers a question. They are an embedder and a reranker for
[memoryd](https://github.com/nicolaswehmeyer/memoryd/tree/main/bindings/python), which has no model itself, and they work
without it too.

This package is a typed mirror of the Rust crate `memoryd-models`. It needs CPython 3.11 or later and has no
dependencies.

```python
from memoryd import Document, Query, Store
from memoryd_models import LocalEmbedder, download

download("multilingual")
model = LocalEmbedder("multilingual")
with Store.open("memory.db") as store:
    store.put_document(Document("fence", "Mira paints the fence blue."))
    store.embed_pending(model)
    question = "Welche Farbe hat der Zaun?"
    for hit in store.search(Query(question, vector=model.embed_query(question))):
        print(hit.reference, "|", hit.text)
```

It prints:

```text
doc:fence#0 | Mira paints the fence blue.
```

`memoryd.EmbeddingWorker.start(store, model)` does the embedding in the background, and
`store.search_reranked(question, LocalReranker("reranker"), depth=20)` puts the best passages into a new order.

## Models

| Name | What it is for | Origin | Files |
|---|---|---|---|
| `english` | vectors for English | BAAI/bge-small-en-v1.5, converted by Xenova, MIT | 35 MB |
| `multilingual` | vectors for around a hundred languages | intfloat/multilingual-e5-small, converted by Xenova, MIT | 135 MB |
| `compact` | the same from a newer and smaller network | hotchpotch/bekko-embedding-v1-a8m, MIT | 164 MB |
| `static` | vectors for 40 languages; the fastest, and finds less | hotchpotch/bekko-static-embedding-v1, MIT | 57 MB |
| `reranker` | scores for English | cross-encoder/ms-marco-MiniLM-L6-v2, converted by Xenova, Apache-2.0 | 24 MB |

`models()` returns this list. Nothing downloads by itself: a model that is not there is a `ModelNotFoundError`, and
`download` fetches it once, from a pinned revision and compared with a checksum. The files go to `memoryd/models` in the
cache folder of the user or to a folder you name. `LocalEmbedder.from_files` takes a model of your own.

A model is loaded by the first call and let go five minutes after the last one. `idle` changes that, and `None` keeps it
as long as the object exists. The memory then goes back to the system. `threads` says how many processors it may use.

## Install from source

You need a Rust toolchain (1.89 or later), a C compiler and [uv](https://docs.astral.sh/uv/). In this folder:

```sh
uv venv --python 3.14
uv pip install --group dev
uv run --no-sync maturin develop --release
uv run --no-sync pytest
```

The tests need no model. With a folder of downloaded ones, they run those too, and with the main package installed also
both together:

```sh
MEMORYD_MODELS=path/to/models uv run --no-sync pytest
```

## Licence

MIT or Apache-2.0, at your option. `THIRD-PARTY-NOTICES` has the licences of what is compiled into the package. The
models have licences of their own, see above.
