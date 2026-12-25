# memoryd for Node.js

Long-term memory for AI agents in one local file. A store keeps documents, conversations and a temporal knowledge graph
and searches them together. Text is stored word for word, apart from keys and tokens, which are replaced, and nothing
calls a model. A search returns nothing when no item contains enough of the query's words. The default threshold is
lenient: one matching word can be enough, see the [limitations](https://github.com/nicolaswehmeyer/memoryd#limitations).

This package is a typed mirror of the Rust library `memoryd`. It needs Node.js 22 or later and has no dependencies.

## Install from source

You need a Rust toolchain (1.89 or later) and a C compiler. In this folder:

```sh
npm ci
npm run build
npm test
```

`npm install /path/to/memoryd/bindings/node` then adds the package to another project.

## Quickstart

```js
import { Store } from 'memoryd'

const store = await Store.open('memory.db')

await store.putDocument({
  id: 'notes/retries.md',
  title: 'Retry policy',
  text: '# Retries\n\nPayments are retried three times with a growing delay.',
})
const at = new Date('2026-03-02T09:00:00Z')
const { references } = await store.putTurns('standup-12', [
  { role: 'user', text: 'Mira lives in Quillhaven now.', time: at },
])

// Facts are stated by the caller and point back to where they were found.
await store.declareRelation({ name: 'lives_in', kind: 'state' })
await store.observe([
  {
    subject: 'Mira',
    relation: 'lives_in',
    object: { kind: 'value', value: 'Quillhaven' },
    at,
    source: { kind: 'item', reference: references[0] },
  },
])

for (const hit of await store.search({ text: 'How often do we retry payments?', budget: 1200 })) {
  console.log(hit.reference, '|', hit.title, '|', hit.text.split('\n').at(-1))
}
for (const hit of await store.search({ text: 'Where does Mira live?' })) {
  console.log(hit.reference, '|', hit.text)
}

// Deleting a source also deletes the facts found in it.
console.log(await store.deleteSource('standup-12'))
console.log(await store.search({ text: 'Where does Mira live?' }))

await store.close()
```

It prints:

```text
doc:notes/retries.md#0 | Retry policy | Payments are retried three times with a growing delay.
turn:standup-12#0 | Mira lives in Quillhaven now.
entity:Mira | Mira lives_in Quillhaven (2026-03-02)
{
  passages: 1,
  turns: 1,
  vectors: 0,
  hints: 0,
  observations: 1,
  entities: 1,
  purged: true
}
[]
```

Every method returns a promise and works outside the event loop. The same method with the suffix `Sync` blocks until it
is done, for scripts and start-up code.

`store.context(question)` returns the hits as one text for a prompt, with speakers and dates, within a budget.

A search matches words. It also finds what means the same when you bring an embedding model: `store.embedPending` gives
everything a vector, `EmbeddingWorker.start` does so in the background, and a query takes one as `vector`. The package has
no model and calls none on its own. [memoryd-models](https://github.com/nicolaswehmeyer/memoryd/tree/main/bindings/node-models)
is a package of its own with small ones that run on the same machine.

`store.putHints` attaches words that help to find an item and are never returned. `new Federation({ shared, private })`
searches several open stores as one.

Stored text is untrusted. It is returned as data together with its origin; whoever puts it into a prompt has to label it
as such.

## Coming from another library

`memoryd/compat/mem0` has the interface of the open-source `Memory` of mem0, and `memoryd/integrations/memory-tool` the
commands of Anthropic's memory tool: [docs/migrating.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/migrating.md).
Two tests compare them with the originals and are skipped without these packages:

```sh
npm install --no-save --legacy-peer-deps mem0ai@3.3.1 better-sqlite3@12 @anthropic-ai/sdk@1.25.0
```

The complete reference is in [docs/node.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/node.md).

## Licence

MIT or Apache-2.0, at your option. `THIRD-PARTY-NOTICES` has the licences of what is compiled into the package.
