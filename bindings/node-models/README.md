# memoryd-models for Node.js

Small models for search by meaning that run on the CPU of the same machine: `LocalEmbedder` turns text into vectors and
`LocalReranker` says how well a passage answers a question. The package [memoryd](../node) takes both, and needs neither.
They also work on their own.

This package is a typed mirror of the Rust library `memoryd-models`. It needs Node.js 22 or later and has no dependencies.

## Install from source

You need a Rust toolchain (1.89 or later) and a C compiler. In this folder:

```sh
npm ci
npm run build
npm test
```

`npm install /path/to/memoryd/bindings/node-models` then adds the package to another project.

## Quickstart

```js
import { EmbeddingWorker, Store } from 'memoryd'
import { LocalEmbedder, download } from 'memoryd-models'

// About 135 MB from huggingface.co, only when they are not there yet. Nothing else uses the network.
await download('multilingual')
const embedder = new LocalEmbedder('multilingual')

const store = await Store.open('memory.db')
const worker = EmbeddingWorker.start(store, embedder)
await store.putDocument({ id: 'trip', text: 'We take the 7:40 from platform 3.' })
await worker.waitUntilIdle(60_000)

const question = 'Wann fährt der Zug?'
const hits = await store.search({ text: question, vector: await embedder.embedQuery(question) })

await store.close()
```

A model is loaded by its first call and leaves the memory five minutes after its last one. `idle` changes that, in
milliseconds, and `null` keeps it. The memory then goes back to the system. `threads` says how much of the machine it may use, `folder` where the models are; by
default that is `memoryd/models` in the cache folder of the user, which the command line tool uses as well.

`new LocalReranker('reranker').score` is a reranker for `store.searchReranked`. `LocalEmbedder.fromFiles` takes a folder
with a model of your own in the ONNX format.

## Models

| Name | Makes | Origin and licence | Files |
|---|---|---|---|
| `english` | vectors for English | BAAI/bge-small-en-v1.5, converted by Xenova, MIT | 35 MB |
| `multilingual` | vectors for around a hundred languages | intfloat/multilingual-e5-small, converted by Xenova, MIT | 135 MB |
| `compact` | the same from a newer and smaller network | hotchpotch/bekko-embedding-v1-a8m, MIT | 164 MB |
| `static` | vectors for 40 languages, very fast, finds less | hotchpotch/bekko-static-embedding-v1, MIT | 57 MB |
| `reranker` | scores for English | cross-encoder/ms-marco-MiniLM-L6-v2, converted by Xenova, Apache-2.0 | 24 MB |

## Tests with real models

They are skipped unless `MEMORYD_MODELS` names a folder with models. They need the package in `../node` to be built.

```sh
MEMORYD_MODELS=/path/to/models npm test
```

`npm run typecheck` also compares the types with those of that package.

## Licence

MIT or Apache-2.0, at your option. `THIRD-PARTY-NOTICES` has the licences of what is compiled into the package. The models
have licences of their own.
