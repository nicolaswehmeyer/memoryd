'use strict'

const assert = require('node:assert/strict')
const { test } = require('node:test')

const { Federation, MemorydError } = require('..')
const { open } = require('./helpers')

/** The same conversation in two stores: what everybody may read, and what was said in private. */
async function scopes(t, options) {
  const [{ store: shared }, { store: own }] = [await open(t), await open(t, options)]
  const time = new Date('2026-01-01T09:00:00Z')
  await shared.putTurns('standup', [{ role: 'user', author: 'Mira', text: 'The harbour fair is on Saturday.', time }])
  await own.putTurns('standup', [{ role: 'user', author: 'Mira', text: 'I skip the harbour fair, too loud.', time }])
  return { shared, own }
}

test('hits say which store they are from', async (t) => {
  const stores = await scopes(t)
  const both = new Federation(stores)
  assert.ok(both instanceof Federation)
  const hits = await both.search('harbour fair')
  assert.deepEqual(
    hits.map(({ store, reference }) => [store, reference]),
    [['shared', 'turn:standup#0'], ['own', 'turn:standup#0']],
  )
  assert.deepEqual(both.searchSync('harbour fair'), hits)
  assert.equal((await both.search({ text: 'harbour fair', limit: 1 })).length, 1)
  assert.equal((await stores.own.search('harbour fair'))[0].store, undefined)
})

test('a context keeps the stores apart', async (t) => {
  const both = new Federation(await scopes(t))
  const { text } = await both.context('harbour fair')
  assert.match(text, /\(shared\)\nMira: The harbour fair is on Saturday\./)
  assert.match(text, /\(own\)\nMira: I skip the harbour fair, too loud\./)
  assert.equal(both.contextSync('harbour fair').text, text)
  const hits = await both.search('harbour fair')
  assert.equal((await both.render(hits)).text, text)
  assert.match(both.renderSync(hits, { references: true }).text, /turn:standup#0/)
})

test('a reranker orders the passages of all stores', async (t) => {
  const both = new Federation(await scopes(t))
  const reranker = async (_, passages) => passages.map((passage) => (passage.includes('loud') ? 1 : 0))
  const hits = await both.searchReranked('harbour fair', reranker, 10)
  assert.deepEqual(hits.map((hit) => [hit.store, hit.scores.reranked]), [['own', 1], ['shared', 0]])
  const failure = new RangeError('no')
  await assert.rejects(both.searchReranked('harbour', () => Promise.reject(failure), 5), (error) => error === failure)
  await assert.rejects(both.searchReranked('harbour', reranker, 0.5), { code: 'INVALID_INPUT' })
})

test('statistics can be shared between stores with the same languages', async (t) => {
  const { shared, own } = await scopes(t)
  const evidence = async (statistics) =>
    (await new Federation({ shared, own }, statistics).search('harbour Saturday')).map((hit) => hit.scores.evidence)
  assert.deepEqual(await evidence(), await evidence('separate'))
  assert.notDeepEqual(await evidence('shared'), await evidence('separate'))
  await own.setLanguages(['de'])
  assert.equal((await evidence('separate')).length, 2)
  await assert.rejects(evidence('shared'), { code: 'INVALID_INPUT' })
  await assert.rejects(evidence('some'), { code: 'INVALID_INPUT', message: /^invalid statistics: / })
})

test('what is no store, twice the same or closed is refused', async (t) => {
  const { shared, own } = await scopes(t)
  assert.throws(() => new Federation({ shared: {} }), (error) => !(error instanceof MemorydError))
  await assert.rejects(new Federation({ a: own, b: own }).search('x'), (error) => {
    return error.code === 'INVALID_INPUT' && error.details.field === 'federation.store'
  })
  assert.deepEqual(await new Federation({}).search('x'), [])
  const both = new Federation({ shared, own })
  await own.close()
  await assert.rejects(both.search('harbour'), { code: 'CLOSED' })
  await assert.rejects(both.render([]), { code: 'CLOSED' })
  assert.throws(() => both.searchSync('harbour'), { code: 'CLOSED' })
})
