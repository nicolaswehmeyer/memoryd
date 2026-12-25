'use strict'

const assert = require('node:assert/strict')
const { copyFileSync, readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { DatabaseSync } = require('node:sqlite')
const { test } = require('node:test')

const { MemorydError, Store } = require('..')
const { closing, folder, lock, open } = require('./helpers')

/** Both forms fail the same way. */
async function fails(call, callSync, code, details) {
  const check = (error) => {
    assert.ok(error instanceof MemorydError && error instanceof Error)
    assert.equal(error.name, 'MemorydError')
    assert.equal(error.code, code)
    assert.deepEqual(error.details, details ?? error.details)
    assert.ok(error.message.length > 0)
    return true
  }
  await assert.rejects(call, check)
  assert.throws(callSync, check)
}

test('each kind of failure has a code and its values', async (t) => {
  const { store, directory } = await open(t)
  const path = join(directory, 'memory.db')
  await store.putDocument({ id: 'a', text: 'Text.' })

  await fails(() => store.source('b'), () => store.sourceSync('b'), 'NOT_FOUND', { kind: 'source', id: 'b' })
  await fails(() => store.entity('b'), () => store.entitySync('b'), 'NOT_FOUND', { kind: 'entity', id: 'b' })
  const item = { kind: 'item', reference: 'doc:a#7' }
  await fails(() => store.openItem('doc:a#7'), () => store.openItemSync('doc:a#7'), 'NOT_FOUND', item)
  await store.putTurns('chat', [{ role: 'user', text: 'x' }])
  const key = { kind: 'key', conversation: 'chat', key: 'k' }
  await fails(() => store.turn('chat', 'k'), () => store.turnSync('chat', 'k'), 'NOT_FOUND', key)
  const part = [{ reference: 'doc:a#0', part: 3, vector: new Float32Array([1]) }]
  await fails(() => store.putVectors('m', part), () => store.putVectorsSync('m', part), 'NOT_FOUND', {
    kind: 'part',
    reference: 'doc:a#0',
    part: 3,
  })
  await fails(
    () => store.putDocument({ id: '', text: 'x' }),
    () => store.putDocumentSync({ id: '', text: 'x' }),
    'INVALID_INPUT',
    { field: 'document.id', reason: 'must not be empty' },
  )
  await fails(() => store.openItem('a#1'), () => store.openItemSync('a#1'), 'INVALID_REFERENCE', { reference: 'a#1' })
  await fails(
    () => store.putTurns('a', [{ role: 'user', text: 'x' }]),
    () => store.putTurnsSync('a', [{ role: 'user', text: 'x' }]),
    'SOURCE_KIND_MISMATCH',
    { id: 'a', expected: 'conversation', actual: 'document' },
  )

  const vectors = (...numbers) => [{ reference: 'doc:a#0', vector: new Float32Array(numbers) }]
  await store.putVectors('one', vectors(1, 0))
  await fails(
    () => store.putVectors('two', vectors(1, 0)),
    () => store.putVectorsSync('two', vectors(1, 0)),
    'MODEL_MISMATCH',
    { stored: 'one', given: 'two' },
  )
  await fails(
    () => store.putVectors('one', vectors(1)),
    () => store.putVectorsSync('one', vectors(1)),
    'DIMENSION_MISMATCH',
    { expected: 2, given: 1 },
  )

  const text = join(directory, 'text.txt')
  writeFileSync(text, 'This is a text file and not a database. '.repeat(100))
  await fails(() => Store.open(text), () => Store.openSync(text), 'NOT_A_STORE', { path: text })

  const file = join(directory, 'export.jsonl')
  await store.export(file)
  await fails(() => Store.import(path, file), () => Store.importSync(path, file), 'NOT_EMPTY', { path })
  const damaged = join(directory, 'damaged.jsonl')
  writeFileSync(damaged, 'not json\n')
  const target = join(directory, 'target.db')
  await fails(() => Store.import(target, damaged), () => Store.importSync(target, damaged), 'IMPORT')
  const missing = join(directory, 'missing.jsonl')
  await fails(() => Store.import(target, missing), () => Store.importSync(target, missing), 'IO', {})

  const nowhere = join(directory, 'no', 'folder.db')
  await fails(() => Store.open(nowhere), () => Store.openSync(nowhere), 'STORAGE', { kind: 'cannotOpen', path: nowhere })
})

test('a file from a newer version is refused', async (t) => {
  const directory = folder(t)
  const path = join(directory, 'memory.db')
  const store = closing(t, Store.openSync(path))
  const { schemaVersion } = store.statsSync()
  store.closeSync()
  const database = new DatabaseSync(path)
  database.exec("UPDATE meta SET value = 999 WHERE key = 'schema_version'")
  database.close()
  const details = { found: 999, supported: schemaVersion }
  await fails(() => Store.open(path), () => Store.openSync(path), 'NEWER_SCHEMA', details)
})

test('an older store is only upgraded when that is wanted', async (t) => {
  const path = join(folder(t), 'memory.db')
  copyFileSync(join(__dirname, '../../../tests/fixtures/stores/0.1.0.store'), path)
  const options = { upgrade: false }
  const details = { found: 3, supported: 6 }
  await fails(() => Store.open(path, options), () => Store.openSync(path, options), 'NEEDS_UPGRADE', details)
  closing(t, await Store.open(path)).closeSync()
  closing(t, await Store.open(path, options))
})

test('a store locked by another writer is busy', async (t) => {
  const { store, directory } = await open(t, { busyTimeout: 20 })
  const unlock = await lock(t, join(directory, 'memory.db'))
  const document = { id: 'a', text: 'x' }
  await fails(() => store.putDocument(document), () => store.putDocumentSync(document), 'BUSY', {})
  await unlock()
  assert.equal((await store.putDocument(document)).added, 1)
})

test('closing waits for running calls and refuses others', async (t) => {
  const { store } = await open(t)
  let finished = 0
  const running = Array.from({ length: 10 }, (_, i) =>
    store.putDocument({ id: `d${i}`, text: 'x' }).then((stored) => (finished += stored.added)),
  )
  assert.throws(() => store.closeSync(), { code: 'INVALID_INPUT', message: /^invalid close: / })
  const closed = store.close()
  await store.close()
  await closed
  await Promise.all(running)
  assert.equal(finished, 10)
  await store.close()
  await fails(() => store.stats(), () => store.statsSync(), 'CLOSED', {})
})

test('using closes the store', async (t) => {
  const path = join(folder(t), 'memory.db')
  const first = closing(t, Store.openSync(path))
  first[Symbol.dispose]()
  assert.throws(() => first.statsSync(), { code: 'CLOSED' })
  const second = closing(t, Store.openSync(path))
  await second[Symbol.asyncDispose]()
  assert.throws(() => second.statsSync(), { code: 'CLOSED' })
})

test('a damaged file is reported as such', async (t) => {
  const directory = folder(t)
  const path = join(directory, 'memory.db')
  const store = closing(t, Store.openSync(path))
  store.putDocumentSync({ id: 'a', text: 'Herons and lakes. '.repeat(3000) })
  store.closeSync()
  const bytes = readFileSync(path)
  writeFileSync(path, bytes.fill(0xff, 4096))
  await assert.rejects(
    async () => {
      const damaged = await Store.open(path)
      try {
        await damaged.document('a')
      } finally {
        await damaged.close()
      }
    },
    { code: 'STORAGE', details: { kind: 'corrupt', path } },
  )
})

test('the limits of the library', async (t) => {
  const { store } = await open(t)
  const refused = (call, field) =>
    assert.rejects(call, (error) => error.code === 'INVALID_INPUT' && error.details.field === field)
  await refused(store.putDocument({ id: 'a', text: 'x'.repeat(16 * 1024 * 1024 + 1) }), 'document.text')
  const fact = { subject: 'a', relation: 'b', object: { kind: 'value', value: 'c' } }
  await refused(store.observe([{ ...fact, weight: 1e13 }]), 'observation.weight')
  await refused(store.observe([{ ...fact, object: { kind: 'value', value: '' } }]), 'observation.object')
  await refused(store.declareRelation({ name: 'b', kind: 'event', halfLifeDays: -1 }), 'relation.halfLifeDays')
  await refused(store.search({ text: 'x', minEvidence: NaN }), 'query.minEvidence')
  await refused(store.search({ text: 'x', mode: 'typeahead' }), 'query.mode')
  await refused(store.putTurns('chat', [{ role: 'user', text: 'x', key: '' }]), 'turn.key')
  await refused(store.putHints([{ target: { kind: 'item', reference: 'entity:a' }, text: 'x' }]), 'hint.target')
})

test('numbers and dates that make no sense are refused', async (t) => {
  const { store } = await open(t)
  for (const limit of [-1, 1.5, NaN, Infinity]) {
    await assert.rejects(store.pendingVectors(limit), { code: 'INVALID_INPUT', message: /^invalid limit: / })
  }
  await assert.rejects(store.search({ text: 'x', perSource: -1 }), { code: 'INVALID_INPUT' })
  await assert.rejects(store.putDocument({ id: 'a', text: 'x', time: new Date('nonsense') }), { code: 'INVALID_INPUT' })
  await assert.rejects(store.putDocument({ id: 'a', text: 'x', time: new Date(8.64e15) }), { code: 'INVALID_INPUT' })
  await assert.rejects(store.setLanguages(['xx']), { code: 'INVALID_INPUT', message: /^invalid languages: / })
  await assert.rejects(store.search({ text: 'x', mode: 'guess' }), {
    code: 'INVALID_INPUT',
    message: 'invalid query.mode: unknown variant `guess`, expected one of `ask`, `inject`, `typeahead`',
  })
  await assert.rejects(store.sources({ kinds: ['page'] }, 1), { code: 'INVALID_INPUT' })
  await assert.rejects(store.declareRelation({ name: 'x', kind: 'page' }), { code: 'INVALID_INPUT' })
})

test('an argument of the wrong type throws an ordinary error', async (t) => {
  const { store } = await open(t)
  const ordinary = (error) => error instanceof Error && !(error instanceof MemorydError)
  assert.throws(() => store.source(1), ordinary)
  assert.throws(() => store.putDocument({ id: 'a' }), ordinary)
  assert.throws(() => store.putDocument({ id: 'a', text: 'x', time: '2026-03-02' }), ordinary)
  assert.throws(() => store.search({ text: 'x', vector: [1, 2] }), ordinary)
  assert.throws(() => store.search({ text: 'x', vector: new Float64Array(2) }), ordinary)
})
