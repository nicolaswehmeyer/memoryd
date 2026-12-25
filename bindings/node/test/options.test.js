'use strict'

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { join } = require('node:path')
const { test } = require('node:test')

const { Store } = require('..')
const { closing, folder, open } = require('./helpers')

const SECRET = 'Authorization: Bearer abcdefghijklmnopqrstuvwxyz0123456789'

const textOf = async (store, reference) => (await store.openItem(reference)).passage.text

test('secrets are redacted unless redaction is off', async (t) => {
  for (const [redaction, redacted] of [[undefined, 1], ['default', 1], ['off', 0]]) {
    const { store } = await open(t, { redaction })
    assert.equal((await store.putDocument({ id: 'a', text: SECRET })).redacted, redacted)
    assert.equal((await textOf(store, 'doc:a#0')) === SECRET, redacted === 0)
  }
})

test('a function redacts every write, also many at a time', async (t) => {
  const { store, directory } = await open(t, { redaction: (text) => text.replaceAll('Heron', '[project]') })
  const writes = Array.from({ length: 20 }, (_, i) => store.putDocument({ id: `d${i}`, text: `Heron ${i}` }))
  for (const stored of await Promise.all(writes)) assert.equal(stored.redacted, 1)
  assert.equal(await textOf(store, 'doc:d7#0'), '[project] 7')

  const file = join(directory, 'export.jsonl')
  await store.export(file)
  const redaction = (text) => text.replaceAll('[project]', '[name]')
  const copy = closing(t, await Store.import(join(directory, 'copy.db'), file, { redaction }))
  assert.equal(await textOf(copy, 'doc:d7#0'), '[name] 7')
})

test('nothing is stored when the function throws or returns no string', async (t) => {
  const failure = new RangeError('no')
  let result = () => {
    throw failure
  }
  const { store } = await open(t, { redaction: (text) => result(text) })
  await assert.rejects(store.putDocument({ id: 'a', text: 'x' }), (error) => error === failure)
  result = () => undefined
  await assert.rejects(store.putDocument({ id: 'a', text: 'x' }), { name: 'MemorydError', code: 'REDACTION' })
  assert.equal((await store.stats()).documents, 0)
  result = (text) => text
  assert.equal((await store.putDocument({ id: 'a', text: 'x' })).added, 1)
})

test('a store with a function refuses writes that block the event loop', async (t) => {
  const redaction = (text) => text
  const { store, directory } = await open(t, { redaction })
  const check = (error) => error.code === 'INVALID_INPUT' && error.details.field === 'redaction'
  const running = store.putDocument({ id: 'a', text: 'x' })
  assert.throws(() => store.putDocumentSync({ id: 'b', text: 'x' }), check)
  assert.throws(() => store.putDocumentsSync([]), check)
  assert.throws(() => Store.importSync(join(directory, 'b.db'), 'export.jsonl', { redaction }), check)
  assert.equal(store.searchSync({ text: 'nothing' }).length, 0)
  await running
  // What has nothing to redact needs no function.
  assert.equal(store.deleteSourceSync('a').passages, 1)
})

test('an open store with a function does not keep the process running', (t) => {
  const script = `
    const { Store } = require(${JSON.stringify(join(__dirname, '..'))})
    Store.open(process.argv[1], { redaction: (text) => text })
      .then((store) => store.putDocument({ id: 'a', text: 'x' }))
      .then((stored) => console.log(stored.added))
  `
  const path = join(folder(t), 'memory.db')
  assert.equal(execFileSync(process.execPath, ['-e', script, path], { timeout: 20_000, encoding: 'utf8' }), '1\n')
  // The process has ended without closing the store. The next one to open it finds everything.
  assert.equal(closing(t, Store.openSync(path)).documentSync('a').text, 'x')
})

test('the tuning reaches the library', async (t) => {
  const { store } = await open(t, { tuning: { passages: { tail: 5, targetMin: 10, targetMax: 20, max: 40 }, askGate: 2 } })
  const stored = await store.putDocument({ id: 'a', text: 'One heron here.\n\nTwo herons there.\n\nThree herons.' })
  assert.ok(stored.references.length > 1)
  assert.deepEqual(await store.search({ text: 'heron' }), [])

  const all = {
    passages: { tail: 1, targetMin: 2, targetMax: 3, max: 4 },
    columns: { title: 1, heading: 1, body: 1, exact: 1, author: 1, hints: 1 },
    saturation: 1,
    lengthPenalty: 0.5,
    lengthPrior: 10,
    commonTermShare: 0.5,
    commonMatches: 10,
    maxQueryTerms: 5,
    maxMatches: 1000,
    minPrefixChars: 3,
    minPartChars: 3,
    prefixWeight: 1,
    partWeight: 1,
    minCollection: 10,
    evidenceTerms: 2,
    askGate: 0,
    injectGate: 0,
    injectGateShort: 0,
    shortPassage: 10,
    injectMinTerms: 1,
    askSimilarity: 0,
    injectSimilarity: 0,
    otherSpeakers: 1,
    candidates: 10,
    candidatesPerSource: 5,
    graphEdges: 2,
  }
  await open(t, { busyTimeout: 5, languages: ['no', 'sv'], tuning: all })
  await assert.rejects(open(t, { redaction: 'on' }), { code: 'INVALID_INPUT' })
  for (const tuning of [{ saturation: -1 }, { lengthPenalty: 2 }, { columns: { body: 0 } }, { askGate: Number.NaN }]) {
    await assert.rejects(open(t, { tuning }), { code: 'INVALID_INPUT' })
  }
})

test('prefixes can be turned off', async (t) => {
  const found = async (minPrefixChars) => {
    const { store } = await open(t, { tuning: { minPrefixChars } })
    await store.putDocument({ id: 'a', text: 'The heronry is full.' })
    return (await store.search({ text: 'heron' })).length
  }
  assert.equal(await found(5), 1)
  assert.equal(await found(null), 0)
})

test('parts of compounds are found, and can be turned off', async (t) => {
  const found = async (minPartChars) => {
    const { store } = await open(t, { languages: ['de'], tuning: { minPartChars } })
    await store.putDocument({ id: 'a', text: 'Der Kellerschlüssel hängt am Haken.' })
    return (await store.search('Schlüssel im Keller')).length
  }
  assert.equal(await found(4), 1)
  assert.equal(await found(null), 0)
})

test('a similarity for the whole store decides when a vector is enough', async (t) => {
  const { store } = await open(t, { tuning: { askSimilarity: 0.9 } })
  await store.putDocument({ id: 'a', text: 'The heron nests in March.' })
  await store.putVectors('model', [{ reference: 'doc:a#0', vector: new Float32Array([1, 0]) }])
  assert.equal((await store.search({ text: 'spring', vector: new Float32Array([1, 0]) })).length, 1)
  assert.equal((await store.search({ text: 'spring', vector: new Float32Array([0, 1]) })).length, 0)
})
