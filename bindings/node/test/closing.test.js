'use strict'

// Closing a store while its calls wait for functions of the caller. A mistake here is not a wrong result but two sides
// that wait for each other, so every case runs in a process of its own that is killed when it does not end.

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { join } = require('node:path')
const { test } = require('node:test')

const { folder } = require('./helpers')

const ROOT = join(__dirname, '..')

/** Runs the body of an async function with a store that has something to embed, and returns what it returns. */
function run(t, body) {
  const path = join(folder(t), 'memory.db')
  const script = `
    const { setTimeout: sleep } = require('node:timers/promises')
    const { EmbeddingWorker, Federation, Store } = require(${JSON.stringify(ROOT)})
    const { Memory } = require(${JSON.stringify(join(ROOT, 'compat', 'mem0.js'))})
    const path = process.argv[1]
    const vector = new Float32Array([1, 2])
    /** An embedder that does something else first. */
    const embedder = (work) => ({
      model: 'm',
      embedPassages: async (texts) => {
        await sleep(20)
        await work()
        return texts.map(() => vector)
      },
      embedQuery: async () => vector,
    })
    const code = (promise) => promise.then(() => 'done', (error) => error.code ?? String(error))
    async function main() {
      const store = await Store.open(path)
      await store.putDocument({ id: 'a', text: 'One heron.' })
      ${body}
    }
    main().then((result) => console.log(JSON.stringify(result)))
  `
  const output = execFileSync(process.execPath, ['-e', script, path], { timeout: 20_000, encoding: 'utf8' })
  assert.notEqual(output, '', 'the process has ended while something was still waiting')
  return JSON.parse(output)
}

test('close waits for a model without blocking the event loop it needs', (t) => {
  const result = run(
    t,
    `const embedded = store.embedPending(embedder(() => sleep(50)))
     const reranked = store.searchReranked('heron', async (_, passages) => (await sleep(50), passages.map(() => 1)), 5)
     await store.close()
     return [await embedded, (await reranked).length, await code(store.stats())]`,
  )
  assert.deepEqual(result, [1, 1, 'CLOSED'])
})

test('a model cannot close the store that waits for it', (t) => {
  const result = run(
    t,
    `const seen = []
     const attempt = async () => seen.push(await code(store.close()))
     seen.push(await store.embedPending(embedder(attempt)))
     const reranker = async (_, passages) => (await sleep(1), await attempt(), passages.map(() => 1))
     seen.push((await store.searchReranked('heron', reranker, 5)).length)
     // Unless it handles the error, the call fails with it.
     seen.push(await code(store.searchReranked('heron', async () => store.close(), 5)))
     seen.push((await store.stats()).documents)
     await store.close()
     return seen`,
  )
  assert.deepEqual(result, ['CLOSE_IN_CALL', 1, 'CLOSE_IN_CALL', 1, 'CLOSE_IN_CALL', 1])
})

test('nor through the model of another store', (t) => {
  const result = run(
    t,
    `const other = await Store.open(path + '.other')
     await other.putDocument({ id: 'a', text: 'Two herons.' })
     const seen = []
     const inner = embedder(async () => {
       seen.push(await code(store.close()), await code(other[Symbol.asyncDispose]()))
     })
     const outer = embedder(async () => seen.push(await other.embedPending(inner)))
     seen.push(await store.embedPending(outer))
     // Outside of its own calls a store can be closed inside a model.
     await store.clearVectors()
     await store.embedPending(embedder(() => other.close()))
     await store.close()
     return seen`,
  )
  assert.deepEqual(result, ['CLOSE_IN_CALL', 'CLOSE_IN_CALL', 1, 1])
})

test('closeSync refuses instead of blocking what it would wait for', (t) => {
  const result = run(
    t,
    `const seen = []
     const attempt = () => {
       try {
         store.closeSync()
       } catch (error) {
         seen.push(error.code)
       }
     }
     await store.embedPending(embedder(attempt))
     // Something to embed, for which the call needs the event loop, so it cannot have ended before the attempt.
     store.putDocumentSync({ id: 'b', text: 'Two herons.' })
     const embedded = store.embedPending(embedder(() => {}))
     attempt()
     await embedded
     store.closeSync()
     return seen`,
  )
  assert.deepEqual(result, ['INVALID_INPUT', 'INVALID_INPUT'])
})

test('a model can use the store, and is refused when it is being closed', (t) => {
  const result = run(
    t,
    `await store.putVectors('m', [{ reference: 'doc:a#0', vector }])
     const seen = []
     const query = { text: 'heron', vector }
     const reranker = async (_, passages) => {
       seen.push(store.searchSync(query).length, (await store.search(query)).length)
       store.putDocumentSync({ id: 'b', text: 'Two herons.' })
       return passages.map(() => 1)
     }
     await store.searchReranked(query, reranker, 5)
     const embedded = store.embedPending(embedder(async () => seen.push(await code(store.stats()))))
     await store.close()
     seen.push(await embedded)
     return seen`,
  )
  assert.deepEqual(result, [1, 1, 'CLOSED', 1])
})

test('a redaction function can begin to close the store, which happens after the call', (t) => {
  const result = run(
    t,
    `await store.close()
     let closed
     const redaction = (text) => {
       closed ??= redacting.close()
       return text
     }
     const redacting = await Store.open(path, { redaction })
     const fact = { subject: 'a', relation: 'b', object: { kind: 'value', value: 'c' } }
     const calls = [redacting.observe([fact]), redacting.putDocument({ id: 'b', text: 'x' })]
     const results = await Promise.all(calls)
     await closed
     return [...results.map(({ added }) => added), await code(redacting.stats())]`,
  )
  assert.deepEqual(result, [1, 1, 'CLOSED'])
})

test('a mem0 memory closes after what it embeds, and its embedder cannot close it', (t) => {
  const result = run(
    t,
    `await store.close()
     const seen = []
     let begun = 0
     const closes = embedder(async () => seen.push(await code(memory.close())))
     const embedPassages = (texts) => (begun++, closes.embedPassages(texts))
     const memory = new Memory({ path, embedder: { ...closes, embedPassages } })
     await memory.add('One', { userId: 'noor' })
     const added = memory.add('Two', { userId: 'noor' }).then(({ results }) => results.length, (error) => error.code)
     while (begun < 2) await sleep(1)
     await memory.close()
     return [...seen, await added]`,
  )
  assert.deepEqual(result, ['CLOSE_IN_CALL', 'CLOSE_IN_CALL', 1])
})

test('a redaction function can read and write in every write', (t) => {
  const result = run(
    t,
    `await store.close()
     const seen = []
     const redaction = (text) => {
       if (text !== 'go') return text
       // The store does not have yet what this is called for.
       seen.push(redacting.statsSync().documents, redacting.deleteSourceSync('old').passages)
       written.push(redacting.putDocument({ id: 'log' + written.length, text: 'x' }))
       return 'gone'
     }
     const written = []
     const redacting = await Store.open(path, { redaction })
     const fact = { subject: 'a', relation: 'b', object: { kind: 'value', value: 'go' } }
     for (const write of [
       () => redacting.observe([fact]),
       () => redacting.putEntity({ id: 'e', name: 'go' }),
       () => redacting.putDocument({ id: 'd', text: 'go' }),
       () => redacting.putTurns('t', [{ role: 'user', text: 'go' }]),
     ]) {
       await redacting.putDocument({ id: 'old', text: 'x' })
       await write()
       await Promise.all(written)
     }
     seen.push((await redacting.entity('e')).name, (await redacting.stats()).documents)
     await redacting.close()
     return seen`,
  )
  assert.deepEqual(result, [2, 1, 3, 1, 4, 1, 6, 1, 'gone', 6])
})

test('during an import a write to the same file is busy', (t) => {
  const result = run(
    t,
    `await store.close()
     const exported = path + '.jsonl'
     const source = await Store.open(path)
     await source.export(exported)
     await source.close()
     const target = path + '.target'
     const other = await Store.open(target, { busyTimeout: 20 })
     const seen = []
     const redaction = (text) => {
       try {
         other.putDocumentSync({ id: 'b', text: 'x' })
       } catch (error) {
         seen.push([error.code, other.statsSync().documents])
       }
       return text
     }
     const imported = await Store.import(target, exported, { redaction })
     const { documents } = await imported.stats()
     await imported.close()
     await other.close()
     return [seen[0], documents]`,
  )
  assert.deepEqual(result, [['BUSY', 0], 1])
})

test('close ends a worker after the step it is in', (t) => {
  const result = run(
    t,
    `let hasBegun = false
     const worker = EmbeddingWorker.start(store, embedder(() => ((hasBegun = true), sleep(50))))
     while (!hasBegun) await sleep(1)
     const seen = []
     try {
       store.closeSync()
     } catch (error) {
       seen.push(error.code)
     }
     const waiting = worker.waitUntilIdle(60_000)
     await store.close()
     seen.push(await waiting, worker.status().embedded, (await worker.stop()).embedded)
     seen.push(await code((async () => EmbeddingWorker.start(store, embedder(() => {})))()))
     return seen`,
  )
  assert.deepEqual(result, ['INVALID_INPUT', false, 1, 1, 'CLOSED'])
})

test('stop waits for the step of the model, and for nobody who waits for the worker', (t) => {
  const result = run(
    t,
    `let [hasBegun, done] = [false, false]
     const slow = embedder(async () => {
       hasBegun = true
       await sleep(50)
       done = true
       throw new Error('no')
     })
     const worker = EmbeddingWorker.start(store, slow)
     while (!hasBegun) await sleep(1)
     const waiting = worker.waitUntilIdle(60_000)
     const { embedded, lastError } = await worker.stop()
     const seen = [done, embedded, lastError.includes('no'), await waiting, await worker.waitUntilIdle(60_000), (await store.stats()).vectors]
     await worker[Symbol.asyncDispose]()
     store.closeSync()
     return seen`,
  )
  assert.deepEqual(result, [true, 0, true, false, false, 0])
})

test('the model of a worker can stop it, but not close the store', (t) => {
  const result = run(
    t,
    `const seen = []
     const worker = EmbeddingWorker.start(store, embedder(async () => {
       seen.push(await code(store.close()))
       await worker.stop()
       seen.push('stopped')
     }))
     while (seen.length < 2) await sleep(5)
     await store.close()
     return [...seen, worker.status().embedded]`,
  )
  assert.deepEqual(result, ['CLOSE_IN_CALL', 'stopped', 1])
})

test('a worker that nobody has kept works on, and closing its store ends it', (t) => {
  const result = run(
    t,
    `require('node:v8').setFlagsFromString('--expose-gc')
     const collect = require('node:vm').runInNewContext('gc')
     let steps = 0
     EmbeddingWorker.start(store, embedder(() => steps++), { delay: 0, interval: 10 })
     // The worker must be there afterwards, whether anything was collected or not.
     for (let i = 0; i < 10; i++) (collect(), await sleep(10))
     await store.putDocument({ id: 'b', text: 'Three herons.' })
     while ((await store.stats()).vectors < 2) await sleep(5)
     await store.close()
     const before = steps
     const again = await Store.open(path)
     await again.putDocument({ id: 'c', text: 'Four herons.' })
     await sleep(100)
     const pending = (await again.pendingVectors(5)).length
     await again.close()
     return [steps - before, pending]`,
  )
  assert.deepEqual(result, [0, 1])
})

test('closing a store of a federation waits for its calls, and its reranker cannot do it', (t) => {
  const result = run(
    t,
    `const other = await Store.open(path + '.other')
     await other.putDocument({ id: 'a', text: 'Two herons.' })
     const stores = new Federation({ store, other })
     const seen = []
     const reranker = async (_, passages) => {
       await sleep(20)
       seen.push(await code(store.close()), await code(other.close()))
       return passages.map(() => 1)
     }
     const query = { text: 'heron', filter: { kinds: ['document'] } }
     const calls = [stores.searchReranked(query, reranker, 5), stores.search(query), stores.context(query)]
     await other.close()
     const [reranked, found, { hits }] = await Promise.all(calls)
     seen.push(reranked.length, found.length, hits.length)
     seen.push(await code(stores.search(query)), (await store.search(query)).length)
     await store.close()
     return seen`,
  )
  assert.deepEqual(result, ['CLOSE_IN_CALL', 'CLOSE_IN_CALL', 2, 2, 2, 'CLOSED', 1])
})
