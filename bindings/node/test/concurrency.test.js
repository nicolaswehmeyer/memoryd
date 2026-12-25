'use strict'

const assert = require('node:assert/strict')
const { join } = require('node:path')
const { test } = require('node:test')
const { Worker } = require('node:worker_threads')

const { defer, lock, open } = require('./helpers')

test('reads finish and the event loop runs while a write is waiting', async (t) => {
  const { store, directory } = await open(t)
  await store.putDocument({ id: 'a', text: 'The heron nests in March.' })

  const unlock = await lock(t, join(directory, 'memory.db'))
  let written = false
  const write = store.putDocument({ id: 'b', text: 'The heron leaves in October.' }).then(() => (written = true))
  for (let i = 0; i < 10; i++) {
    assert.equal((await store.search({ text: 'heron' })).length, 1)
  }
  assert.equal(store.searchSync({ text: 'heron' }).length, 1)
  assert.equal(written, false)
  await unlock()
  await write
  assert.equal((await store.search({ text: 'heron' })).length, 2)
})

test('a worker thread has its own error class', async (t) => {
  const { directory } = await open(t)
  const script = `
    const { parentPort, workerData } = require('node:worker_threads')
    const { MemorydError, Store } = require(workerData.package)
    const store = Store.openSync(workerData.path)
    store.source('missing').catch(async (error) => {
      await store.close()
      parentPort.postMessage([error instanceof MemorydError, error.code])
    })
  `
  const workerData = { package: join(__dirname, '..'), path: join(directory, 'memory.db') }
  for (let i = 0; i < 2; i++) {
    const worker = new Worker(script, { eval: true, workerData })
    defer(t, () => worker.terminate())
    const message = await new Promise((resolve, reject) => worker.once('message', resolve).once('error', reject))
    assert.deepEqual(message, [true, 'NOT_FOUND'])
  }
})

test('a thread can end in the middle of a step of an embedding worker', async (t) => {
  const { directory } = await open(t)
  const script = `
    const { parentPort, workerData } = require('node:worker_threads')
    const { EmbeddingWorker, Store } = require(workerData.package)
    const store = Store.openSync(workerData.path)
    store.putDocumentSync({ id: 'a', text: 'One heron.' })
    const embedPassages = () => new Promise(() => parentPort.postMessage('called'))
    EmbeddingWorker.start(store, { model: 'm', embedPassages, embedQuery: () => {} })
    setInterval(() => {}, 1000)
  `
  const workerData = { package: join(__dirname, '..'), path: join(directory, 'memory.db') }
  const worker = new Worker(script, { eval: true, workerData })
  defer(t, () => worker.terminate())
  await new Promise((resolve, reject) => worker.once('message', resolve).once('error', reject))
  assert.equal(await worker.terminate(), 1)
})
