'use strict'

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { lookup } = require('node:dns/promises')
const { join } = require('node:path')
const { test } = require('node:test')

const { folder, open } = require('./helpers')

/** Counts two letters. Its methods need `this`, as those of a class do. */
class Letters {
  model = 'letters@1'
  batches = []

  async embedPassages(texts) {
    this.batches.push(texts)
    return texts.map((text) => this.embedQuery(text))
  }

  embedQuery(text) {
    return new Float32Array([1 + text.split('a').length, 1 + text.split('e').length])
  }
}

test('pending passages are embedded in batches', async (t) => {
  const { store } = await open(t)
  const turns = Array.from({ length: 300 }, (_, number) => ({ role: 'user', author: 'Mira', text: `Note ${number}` }))
  await store.putTurns('chat', turns)
  const letters = new Letters()
  assert.equal(await store.embedPending(letters), 300)
  assert.ok(letters.batches.length > 1)
  assert.equal(letters.batches[0][0], 'Mira: Note 0')
  assert.equal(await store.embedPending(letters), 0)
  assert.equal(await store.vectorModel(), 'letters@1')

  const question = 'a bird in spring'
  assert.deepEqual(await store.search(question), [])
  assert.ok((await store.search({ text: question, vector: letters.embedQuery(question) })).length > 0)
})

test('the similarity an embedder knows is recorded in a store without one', async (t) => {
  for (const [minSimilarity, before, after] of [[0.7, null, 0.7], [0.7, 0.4, 0.4], [undefined, null, undefined]]) {
    const { store } = await open(t)
    await store.putDocument({ id: 'a', text: 'One heron.' })
    if (before !== null) {
      await store.putVectors('letters@1', [{ reference: 'doc:a#0', vector: new Float32Array([1, 2]) }])
      await store.setMinSimilarity(before)
      await store.putDocument({ id: 'b', text: 'Two herons.' })
    }
    await store.embedPending(Object.assign(new Letters(), { minSimilarity }))
    assert.equal((await store.stats()).vectorMinSimilarity, after)
  }
})

test('a reranker decides the order of the best passages', async (t) => {
  const { store } = await open(t)
  const documents = ['One heron.', 'Two herons there.', 'A heron at the lake.'].map((text, id) => ({ id: `${id}`, text }))
  await store.putDocuments(documents)
  const before = (await store.search('heron')).map((hit) => hit.source)
  const seen = []
  const reranker = async (query, passages) => {
    seen.push([query, passages.length])
    return passages.map((_, index) => index)
  }
  const hits = await store.searchReranked({ text: 'heron' }, reranker, 2)
  assert.deepEqual(seen, [['heron', 2]])
  assert.deepEqual(hits.map((hit) => hit.source), [before[1], before[0], before[2]])
  assert.deepEqual(hits.map((hit) => hit.scores.reranked), [1, 0, undefined])
  const synchronous = await store.searchReranked('heron', (_, passages) => passages.map(() => 0), 10)
  assert.equal(synchronous.length, 3)
  await assert.rejects(store.searchReranked('heron', reranker, -1), { code: 'INVALID_INPUT' })
})

test('what a model throws is passed on, and a wrong answer is a MODEL error', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.' })
  const failure = new RangeError('no')
  const throwing = () => {
    throw failure
  }
  const rejecting = () => Promise.reject(failure)
  const embedder = (embedPassages) => ({ model: 'm', embedPassages, embedQuery: throwing })
  for (const fails of [throwing, rejecting]) {
    await assert.rejects(store.embedPending(embedder(fails)), (error) => error === failure)
    await assert.rejects(store.searchReranked('heron', fails, 5), (error) => error === failure)
  }
  for (const answer of [() => [], () => 'text', async () => undefined, () => [[1, 2]]]) {
    await assert.rejects(store.embedPending(embedder(answer)), { name: 'MemorydError', code: 'MODEL' })
  }
  for (const answer of [() => [], () => ['1'], async () => undefined, () => [NaN]]) {
    await assert.rejects(store.searchReranked('heron', answer, 5), { name: 'MemorydError', code: 'MODEL' })
  }
  assert.equal((await store.stats()).vectors, 0)
  assert.throws(() => store.embedPending({ model: 'm' }))
})

test('models at work do not take threads from what they need themselves', async (t) => {
  const stores = await Promise.all(Array.from({ length: 8 }, () => open(t)))
  const letters = new Letters()
  const embedder = {
    model: 'm',
    embedPassages: async (texts) => {
      await lookup('localhost')
      return letters.embedPassages(texts)
    },
    embedQuery: letters.embedQuery,
  }
  const embedded = stores.map(async ({ store }) => {
    await store.putDocument({ id: 'a', text: 'One heron.' })
    const count = store.embedPending(embedder)
    await store.close()
    return count
  })
  assert.deepEqual(await Promise.all(embedded), Array(8).fill(1))
})

test('a process ends after a model has been used', (t) => {
  const script = `
    const { Store } = require(${JSON.stringify(join(__dirname, '..'))})
    async function run() {
      const store = await Store.open(process.argv[1])
      await store.putDocument({ id: 'a', text: 'x' })
      const embedPassages = (texts) => new Promise((done) => setTimeout(done, 20, texts.map(() => new Float32Array(2))))
      console.log(await store.embedPending({ model: 'm', embedPassages, embedQuery: () => {} }))
      await store.close()
    }
    run()
  `
  const path = join(folder(t), 'memory.db')
  assert.equal(execFileSync(process.execPath, ['-e', script, path], { timeout: 20_000, encoding: 'utf8' }), '1\n')
})
