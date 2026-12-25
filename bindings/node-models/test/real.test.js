'use strict'

// Runs real models, when MEMORYD_MODELS names a folder that has some. Needs the package memoryd built next to this one.

const assert = require('node:assert/strict')
const { mkdtempSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
const { test } = require('node:test')

const { LocalEmbedder, LocalReranker, has, models } = require('..')

const folder = process.env.MEMORYD_MODELS

/** A test of one model, skipped where it is not there. */
function withModel(name, work) {
  test(`the model ${name}`, { skip: folder === undefined && 'MEMORYD_MODELS is not set' }, async (t) => {
    if (await has(name, folder)) await work(t, name)
    else t.skip(`it is not in ${folder}`)
  })
}

async function open(t) {
  const { Store } = require('../../node')
  const directory = mkdtempSync(join(tmpdir(), 'memoryd-models-'))
  const store = await Store.open(join(directory, 'memory.db'))
  t.after(async () => {
    await store.close()
    rmSync(directory, { recursive: true, maxRetries: 5 })
  })
  await store.putDocument({ id: 'train', text: 'The railway service departs from platform three at noon.' })
  await store.putDocument({ id: 'soup', text: 'Peel the carrots and boil them with an onion.' })
  return store
}

const QUESTION = 'When does my train leave?'

for (const { name } of models().filter(({ vectorModel }) => vectorModel !== undefined)) {
  withModel(name, async (t) => {
    const { EmbeddingWorker } = require('../../node')
    const store = await open(t)
    const embedder = new LocalEmbedder(name, { folder, idle: 60_000 })
    assert.equal(embedder.isLoaded(), false)
    let ticks = 0
    const timer = setInterval(() => (ticks += 1), 1)
    const loading = embedder.embedQuery(QUESTION)
    // Answers at once, also while the model is being loaded.
    assert.equal(typeof embedder.isLoaded(), 'boolean')
    const vector = await loading
    clearInterval(timer)
    assert.ok(ticks > 1, 'the event loop was blocked')
    assert.ok(vector instanceof Float32Array)
    assert.equal(embedder.isLoaded(), true)

    assert.equal(await store.embedPending(embedder), 2)
    const stats = await store.stats()
    assert.deepEqual([stats.vectorModel, stats.vectorMinSimilarity], [embedder.model, embedder.minSimilarity])
    assert.equal((await store.search({ text: QUESTION, vector }))[0].source, 'train')

    const worker = EmbeddingWorker.start(store, embedder, { delay: 0 })
    await store.putDocument({ id: 'more', text: 'The night train has a dining car.' })
    assert.equal(await worker.waitUntilIdle(60_000), true)
    await worker.stop()
    assert.equal((await store.stats()).vectors, 3)
    await embedder.unload()
    assert.equal(embedder.isLoaded(), false)
  })
}

withModel('reranker', async (t) => {
  const store = await open(t)
  const { score } = new LocalReranker('reranker', { folder })
  const hits = await store.searchReranked({ text: 'boil platform', minEvidence: 0 }, score, 10)
  assert.equal(hits.length, 2)
  const scores = await score(QUESTION, ['Peel the carrots.', 'The train leaves at noon.'])
  assert.ok(scores[1] > scores[0])
})
