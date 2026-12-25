'use strict'

const assert = require('node:assert/strict')
const { test } = require('node:test')

const { open } = require('./helpers')

const TRAIN = 'When does the train leave?'
const item = (reference) => ({ kind: 'item', reference })

test('hints find an item and are in nothing that is returned', async (t) => {
  const { store } = await open(t, { embedHints: true })
  await store.putDocument({ id: 'trip', title: 'Trip', text: 'We take the 7:40 from platform 3.' })
  await store.putTurns('chat', [{ role: 'user', author: 'Mira', text: 'Olin brings the maps.' }])
  assert.deepEqual(await store.search(TRAIN), [])

  const hints = [
    { target: item('doc:trip#0'), text: 'train leave railway' },
    { target: { kind: 'source', id: 'chat' }, text: 'train leave luggage' },
  ]
  assert.equal(await store.putHints(hints), 2)
  assert.equal(await store.putHints(hints), 0)
  assert.equal((await store.stats()).hints, 2)
  const hits = await store.search({ text: TRAIN, metadata: true })
  assert.deepEqual(hits.map((hit) => hit.source).sort(), ['chat', 'trip'])

  const returned = [
    hits,
    await store.context(TRAIN),
    await store.render(hits, { references: true }),
    await store.openItem('doc:trip#0'),
    await store.openItem('turn:chat#0'),
    await store.document('trip'),
    await store.turns('chat'),
    await store.sources({}, 10),
    await store.pendingHints({}, 10),
  ]
  assert.doesNotMatch(JSON.stringify(returned), /railway|luggage/)
  // These are for them.
  assert.equal(await store.hint(hints[0].target), 'train leave railway')
  const [pending] = await store.pendingVectors(1)
  assert.equal(pending.hints, 'train leave railway')
  assert.ok(pending.textToEmbed.endsWith('\ntrain leave railway'))
})

test('hints are listed as pending, removed and go with their text', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'trip', title: 'Trip', text: '# Way\n\nPlatform 3.', collection: 'a' })
  await store.putTurns('chat', [{ role: 'user', author: 'Mira', text: 'Two maps.' }])
  assert.deepEqual(await store.pendingHints({}, 10), [
    { reference: 'doc:trip#0', title: 'Trip', heading: 'Way', text: '# Way\n\nPlatform 3.' },
    { reference: 'turn:chat#0', heading: '', role: 'user', author: 'Mira', text: 'Two maps.' },
  ])
  assert.equal((await store.pendingHints({ collections: ['a'] }, 10)).length, 1)

  const target = item('doc:trip#0')
  await store.putHints([{ target, text: '' }])
  assert.deepEqual((await store.pendingHints({}, 10)).map(({ reference }) => reference), ['turn:chat#0'])
  assert.equal(await store.hint(target), '')
  assert.deepEqual(await store.deleteHints([target, item('turn:chat#0')]), {
    passages: 0,
    turns: 0,
    vectors: 0,
    hints: 1,
    observations: 0,
    entities: 0,
    purged: true,
  })
  assert.equal(await store.hint(target), null)
  assert.equal((await store.pendingHints({}, 10)).length, 2)

  await store.putHints([{ target, text: 'train' }])
  assert.equal((await store.deleteSource('trip')).hints, 1)
  await assert.rejects(store.hint(target), { code: 'NOT_FOUND' })
})

test('hints are redacted and stored all or none', async (t) => {
  const { store } = await open(t, { redaction: (text) => text.replaceAll('secret', '[secret]') })
  await store.putDocument({ id: 'a', text: 'x' })
  const target = { kind: 'source', id: 'a' }
  const hints = [{ target, text: 'secret' }]
  assert.throws(() => store.putHintsSync(hints), { code: 'INVALID_INPUT' })
  await assert.rejects(store.putHints([...hints, { target: item('doc:a#7'), text: 'x' }]), { code: 'NOT_FOUND' })
  assert.equal(await store.hint(target), null)
  await store.putHints(hints)
  assert.equal(await store.hint(target), '[secret]')
})
