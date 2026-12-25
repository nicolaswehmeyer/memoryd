'use strict'

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { join } = require('node:path')
const { test } = require('node:test')
const { setTimeout: sleep } = require('node:timers/promises')

const { EmbeddingWorker, Federation, Store } = require('..')
const { defer, folder, open } = require('./helpers')

const PATIENCE = 20_000

/** Its methods need `this`, as those of a class do. */
class Letters {
  model = 'letters@1'
  minSimilarity = 0.7

  async embedPassages(texts) {
    return texts.map((text) => this.embedQuery(text))
  }

  embedQuery(text) {
    return new Float32Array([1 + text.split('a').length, 1 + text.split('e').length])
  }
}

function start(t, store, embedder, options) {
  const worker = EmbeddingWorker.start(store, embedder, options)
  defer(t, () => worker.stop())
  return worker
}

test('a worker embeds what is there and what comes', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.' })
  const worker = start(t, store, new Letters(), { delay: 0, interval: 50 })
  assert.ok(worker instanceof EmbeddingWorker)
  assert.equal(await worker.waitUntilIdle(PATIENCE), true)
  assert.deepEqual(worker.status(), { embedded: 1, isIdle: true })
  await store.putTurns('chat', [{ role: 'user', text: 'Two herons.' }])
  assert.equal(await worker.waitUntilIdle(PATIENCE), true)
  const { vectors, vectorMinSimilarity } = await store.stats()
  assert.deepEqual([vectors, vectorMinSimilarity], [2, 0.7])

  assert.equal((await worker.stop()).embedded, 2)
  assert.equal(worker.status().embedded, 2)
  await store.putDocument({ id: 'b', text: 'Three herons.' })
  assert.equal((await store.pendingVectors(5)).length, 1)
  assert.equal(await worker.waitUntilIdle(PATIENCE), false)
})

test('writes and searches go on while a slow model works', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.' })
  const letters = new Letters()
  let go
  const gate = new Promise((resolve) => (go = resolve))
  const embedPassages = async (texts) => (await gate, letters.embedPassages(texts))
  const worker = start(t, store, { model: 'm', embedPassages, embedQuery: () => letters.embedQuery('') }, { delay: 0 })
  assert.equal(await worker.waitUntilIdle(20), false)
  await store.putDocument({ id: 'b', text: 'Two herons.' })
  assert.equal((await store.search('herons')).length, 2)
  assert.equal((await new Federation({ store }).search('herons')).length, 2)
  assert.deepEqual(worker.status(), { embedded: 0, isIdle: false })
  go()
  assert.equal(await worker.waitUntilIdle(PATIENCE), true)
  assert.equal(worker.status().embedded, 2)
})

test('a worker says why its model fails and tries again', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.' })
  const letters = new Letters()
  let isDown = true
  const embedPassages = (texts) => (isDown ? Promise.reject(new RangeError('no model')) : letters.embedPassages(texts))
  const worker = start(t, store, { model: 'm', embedPassages, embedQuery: () => {} }, { interval: 10 })
  while (worker.status().lastError === undefined) await sleep(5)
  assert.match(worker.status().lastError, /no model/)
  assert.equal(worker.status().isIdle, false)
  isDown = false
  assert.equal(await worker.waitUntilIdle(PATIENCE), true)
  assert.deepEqual(worker.status(), { embedded: 1, isIdle: true })
})

test('stop returns what the step it waits for has done', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.' })
  const letters = new Letters()
  let hasBegun = false
  const embedPassages = async (texts) => ((hasBegun = true), await sleep(30), letters.embedPassages(texts))
  const worker = start(t, store, { model: 'm', embedPassages, embedQuery: () => {} })
  // A worker does not keep the process running, so a promise that only its embedder resolves could wait forever.
  while (!hasBegun) await sleep(1)
  assert.equal(worker.status().embedded, 0)
  assert.equal((await worker.stop()).embedded, 1)
  store.closeSync()
})

test('what makes no sense is refused', async (t) => {
  const { store } = await open(t)
  const letters = new Letters()
  assert.throws(() => EmbeddingWorker.start(store, letters, { delay: -1 }), { code: 'INVALID_INPUT' })
  assert.throws(() => EmbeddingWorker.start(store, { model: 'm' }))
  assert.throws(() => new EmbeddingWorker(), TypeError)
  const worker = start(t, store, letters)
  await assert.rejects(worker.waitUntilIdle(Infinity), { code: 'INVALID_INPUT', message: /^invalid patience: / })
})

for (const [name, work, patience] of [
  ['that is idle', '() => {}', PATIENCE / 2],
  ['in the middle of a step', '() => new Promise(() => {})', 200],
]) {
  test(`a worker ${name} does not keep the process running`, (t) => {
    const script = `
      const { EmbeddingWorker, Store } = require(${JSON.stringify(join(__dirname, '..'))})
      async function run() {
        const store = await Store.open(process.argv[1])
        await store.putDocument({ id: 'a', text: 'x' })
        const work = ${work}
        const embedPassages = async (texts) => (await work(), texts.map(() => new Float32Array([1])))
        const worker = EmbeddingWorker.start(store, { model: 'm', embedPassages, embedQuery: () => {} })
        console.log(await worker.waitUntilIdle(${patience}))
      }
      run()
    `
    const path = join(folder(t), 'memory.db')
    const output = execFileSync(process.execPath, ['-e', script, path], { timeout: PATIENCE, encoding: 'utf8' })
    assert.equal(output, `${name === 'that is idle'}\n`)
    // The process has not closed the store. The next one to open it does.
    Store.openSync(path).closeSync()
  })
}
