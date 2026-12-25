'use strict'

const assert = require('node:assert/strict')
const { readFileSync, statSync } = require('node:fs')
const { join } = require('node:path')
const { test } = require('node:test')

const { Store, forContext } = require('..')
const { closing, folder, open } = require('./helpers')

const DAY = 24 * 60 * 60 * 1000
const MARCH = new Date('2026-03-02T09:00:00.123Z')

test('a document is stored, found, opened and deleted', async (t) => {
  const { store } = await open(t)
  const stored = await store.putDocument({
    id: 'notes/retries.md',
    title: 'Retry policy',
    text: '# Retries\n\nPayments are retried three times with a growing delay.',
    collection: 'heron',
    time: MARCH,
    metadata: { tags: ['payments'], nested: { count: 2, ratio: 0.5 }, none: null },
  })
  assert.deepEqual(stored, {
    source: 'notes/retries.md',
    created: true,
    references: ['doc:notes/retries.md#0'],
    added: 1,
    changed: 0,
    unchanged: 0,
    removed: 0,
    observationsRemoved: 0,
    metadataChanged: false,
    redacted: 0,
  })

  const [hit, ...others] = await store.search({ text: 'how often do we retry payments?' })
  assert.equal(others.length, 0)
  assert.equal(hit.reference, 'doc:notes/retries.md#0')
  assert.equal(hit.kind, 'document')
  assert.equal(hit.title, 'Retry policy')
  assert.equal(hit.heading, 'Retries')
  assert.equal(hit.collection, 'heron')
  assert.deepEqual(hit.time, MARCH)
  assert.equal(hit.truncated, false)
  assert.deepEqual(hit.merged, [])
  assert.ok(hit.channels.includes('lexical'))
  assert.ok(hit.scores.fused > 0 && hit.scores.evidence > 0 && hit.scores.evidence <= 1)
  assert.ok(!('role' in hit) && !('similarity' in hit.scores))

  const item = await store.openItem(hit.reference)
  assert.equal(item.kind, 'document')
  assert.ok(item.passage.text.startsWith('# Retries'))
  assert.equal(item.before, undefined)
  assert.deepEqual(item.source, await store.source('notes/retries.md'))
  assert.deepEqual(item.source, {
    id: 'notes/retries.md',
    kind: 'document',
    title: 'Retry policy',
    collection: 'heron',
    created: MARCH,
    updated: MARCH,
    metadata: { tags: ['payments'], nested: { count: 2, ratio: 0.5 }, none: null },
  })

  const deleted = await store.deleteSource('notes/retries.md')
  assert.deepEqual(deleted, { passages: 1, turns: 0, vectors: 0, hints: 0, observations: 0, entities: 0, purged: true })
  assert.deepEqual(await store.search({ text: 'payments' }), [])
})

test('sources are filtered by collection prefix and by metadata', async (t) => {
  const { store } = await open(t)
  const text = 'The heron nests early.'
  await store.putDocuments([
    { id: 'a', text, collection: 'mira', metadata: { topic: 'birds', year: 2026 } },
    { id: 'b', text, collection: 'mira/planner', metadata: { topic: 'birds' } },
    { id: 'c', text, collection: 'mirabel' },
  ])
  await store.putTurns({ id: 'chat', collection: 'mira', metadata: { topic: 'birds' } }, [
    { role: 'user', text, metadata: { year: 2026 } },
    { role: 'user', text: `${text} Again.`, metadata: { topic: 'none' } },
  ])
  const found = async (filter) =>
    (await store.search({ text: 'heron', filter })).map(({ reference }) => reference).sort()
  assert.deepEqual(await found({ collectionPrefixes: ['mira'] }), ['doc:a#0', 'doc:b#0', 'turn:chat#0', 'turn:chat#1'])
  assert.deepEqual(await found({ collections: ['mirabel'], collectionPrefixes: ['mira/planner'] }), ['doc:b#0', 'doc:c#0'])
  assert.deepEqual(await found({ metadata: { topic: 'birds', year: 2026 } }), ['doc:a#0', 'turn:chat#0'])
  await assert.rejects(store.sources({ metadata: ['a'] }, 1), { code: 'INVALID_INPUT', message: /^invalid filter\.metadata: / })
  assert.deepEqual(await store.collections({ collectionPrefixes: ['mira'] }), [
    { name: 'mira', sources: 2 },
    { name: 'mira/planner', sources: 1 },
  ])
})

test('hits become text for a prompt', async (t) => {
  const { store } = await open(t)
  await store.putTurns({ id: 'c-7', title: 'Coffee' }, [
    { role: 'user', author: 'Olin', text: 'Is that a new boat?', time: new Date('2026-05-20T10:00:00Z') },
    { role: 'user', author: 'Mira', text: 'Repainted the hull last week.', time: new Date('2026-05-20T10:01:00Z') },
  ])
  const question = 'What did Mira do to the hull?'
  const text = [
    '## Coffee, Wednesday, 2026-05-20',
    'Olin: Is that a new boat?',
    'Mira: Repainted the hull last week [2026-05-11 to 2026-05-19].',
  ].join('\n')
  const context = await store.context(question)
  assert.equal(context.text, text)
  assert.deepEqual(store.contextSync({ text: question }), context)

  const hits = await store.search(forContext(question))
  assert.deepEqual(await store.render(hits), context)
  assert.match(store.renderSync(hits, { references: true }).text, /^Mira \(turn:c-7#1\): /m)
  const [beside] = hits.filter((hit) => hit.author === 'Olin')
  assert.deepEqual(beside.channels, ['neighbours'])
  assert.ok(!('evidence' in beside.scores))
  assert.equal((await store.search({ text: question, channels: { neighbours: false } })).length, 1)

  const short = await store.render(hits, { budget: 100 })
  assert.ok(short.text.length <= 100 && short.hits.length === 1)
  assert.equal((await store.render(hits, { budget: null })).text, text)
  assert.equal(context.confidence, Math.max(...hits.map((hit) => hit.scores.confidence ?? 0)))
  assert.deepEqual(await store.render([]), { text: '', hits: [] })
  await assert.rejects(store.render([{ text: 'x' }]), { code: 'INVALID_INPUT', message: /^invalid hits: / })
})

test('a query can ask for a least confidence', async (t) => {
  const { store } = await open(t)
  await store.putTurns('chat', [
    { role: 'user', text: 'Which heron nests first?' },
    { role: 'assistant', text: 'The grey one.' },
  ])
  const query = { text: 'heron volcano basalt', recent: 0 }
  const [hit, beside] = await store.search(query)
  assert.ok(hit.scores.confidence > 0 && beside.scores.confidence === undefined)
  const sure = await store.search({ ...query, minConfidence: hit.scores.confidence })
  assert.deepEqual(sure.map(({ reference }) => reference), [hit.reference])
  assert.deepEqual(await store.search({ ...query, minConfidence: hit.scores.confidence + 0.01 }), [])
  assert.deepEqual(await store.context({ ...query, minConfidence: 0.5001 }), { text: '', hits: [] })
  await assert.rejects(store.search({ ...query, minConfidence: NaN }), { message: /^invalid query\.minConfidence: / })
})

test('a turn of somebody else counts less when the query names a speaker', async (t) => {
  const scores = async (otherSpeakers) => {
    const { store } = await open(t, { tuning: { otherSpeakers } })
    await store.putTurns('chat', [
      { role: 'user', author: 'Mira', text: 'I painted the fence.' },
      { role: 'user', author: 'Olin', text: 'I painted the fence.' },
    ])
    const hits = await store.search({ text: 'What did Mira paint, the fence?', channels: { neighbours: false } })
    return hits.map((hit) => [hit.author, hit.scores.fused])
  }
  const [[first, best], [, other]] = await scores(undefined)
  assert.equal(first, 'Mira')
  assert.ok(other < best)
  const equal = await scores(1)
  assert.ok(equal[1][1] / equal[0][1] > other / best)
})

test('a query for a context has no budget and a limit that fills it', () => {
  const { limit, ...query } = forContext({ text: 'heron', budget: 2000, mode: 'inject' })
  assert.deepEqual(query, { text: 'heron', budget: null, mode: 'inject' })
  assert.ok(limit > forContext({ text: 'heron', budget: 1000 }).limit)
  assert.equal(forContext({ text: 'heron', limit: 3 }).limit, 3)
  assert.throws(() => forContext({ text: 'heron', limit: -1 }), { code: 'INVALID_INPUT' })
})

test('a single turn is deleted and its number is not given again', async (t) => {
  const { store } = await open(t)
  const metadata = { call: { id: 'c1' } }
  await store.putTurns('chat', [{ role: 'user', text: 'One' }, { role: 'tool', text: 'Two', metadata }])
  assert.deepEqual((await store.turns('chat')).map((turn) => turn.metadata), [null, metadata])
  assert.equal((await store.deleteTurn('turn:chat#1')).turns, 1)
  await assert.rejects(store.deleteTurn('turn:chat#1'), { code: 'NOT_FOUND' })
  await assert.rejects(store.deleteTurn('doc:a#0'), { code: 'INVALID_INPUT' })
  assert.deepEqual((await store.putTurns('chat', [{ role: 'user', text: 'Three' }])).references, ['turn:chat#2'])
})

test('several documents are stored together and read back whole', async (t) => {
  const { store } = await open(t)
  const text = '# One\n\nHerons.\n\n# Two\n\n' + 'Lakes and rivers. '.repeat(100)
  const documents = [
    { id: 'a', text, title: 'Birds', collection: 'nature', time: MARCH, metadata: { n: 1 } },
    { id: 'b', text: 'Short.' },
  ]
  const stored = await store.putDocuments(documents)
  assert.deepEqual(stored.map((one) => one.source), ['a', 'b'])
  assert.deepEqual(await store.document('a'), documents[0])
  const again = await store.putDocument(await store.document('b'))
  assert.equal(again.unchanged, 1)
  assert.equal(again.metadataChanged, false)
  assert.equal((await store.putDocument({ ...documents[0], title: 'Water' })).metadataChanged, true)

  await assert.rejects(store.putDocuments([{ id: 'c', text: 'x' }, { id: '', text: 'x' }]), { code: 'INVALID_INPUT' })
  await assert.rejects(store.document('c'), { code: 'NOT_FOUND' })
  assert.deepEqual(await store.putDocuments([]), [])
})

test('metadata is stored the way JSON.stringify writes it', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'x', metadata: { at: MARCH, gone: undefined } })
  assert.deepEqual((await store.source('a')).metadata, { at: MARCH.toISOString() })
  await store.putDocument({ id: 'b', text: 'x', title: undefined })
  assert.equal((await store.source('b')).metadata, null)
  const cycle = {}
  cycle.self = cycle
  assert.throws(() => store.putDocument({ id: 'c', text: 'x', metadata: cycle }), TypeError)
})

test('turns are added once, to a conversation given by id or as an object', async (t) => {
  const { store } = await open(t)
  const turn = { role: 'user', author: 'mira', time: MARCH, text: 'Move the release to Thursday.' }
  const first = await store.putTurns({ id: 'standup', title: 'Planning', collection: 'heron', metadata: [1] }, [turn])
  assert.equal(first.added, 1)
  const reply = { role: 'assistant', text: 'Done.' }
  const second = await store.putTurns('standup', [turn, reply])
  assert.equal(second.unchanged, 1)
  assert.equal(second.added, 1)

  const item = await store.openItem('turn:standup#0')
  assert.equal(item.kind, 'turn')
  assert.deepEqual(item.turn, { reference: 'turn:standup#0', metadata: null, ...turn })
  assert.equal(item.after.text, 'Done.')
  assert.ok(item.after.time instanceof Date)
  assert.equal(item.source.title, 'Planning')
  assert.deepEqual(item.source.metadata, [1])

  const turns = await store.turns('standup')
  assert.deepEqual(turns.map((one) => one.text), [turn.text, 'Done.'])
  assert.deepEqual(turns[0], item.turn)

  const [hit] = await store.search({ text: 'release Thursday' })
  assert.equal(hit.role, 'user')
  assert.equal(hit.author, 'mira')
})

test('sources and searches are filtered', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'old', text: 'The heron nests early.', collection: 'birds', time: new Date(MARCH - DAY) })
  await store.putDocument({ id: 'new', text: 'The heron nests late.', collection: 'birds', time: MARCH })
  await store.putTurns('chat', [{ role: 'user', text: 'Where is the heron?', time: MARCH }])

  const ids = async (filter, limit = 10) => (await store.sources(filter, limit)).map((source) => source.id)
  assert.equal((await ids({})).length, 3)
  assert.deepEqual(await ids({ collections: ['birds'] }), ['new', 'old'])
  assert.deepEqual(await ids({ collections: ['birds'] }, 1), ['new'])
  assert.deepEqual(await ids({ before: MARCH }), ['old'])
  assert.deepEqual(await ids({ kinds: ['turn'] }), ['chat'])
  assert.deepEqual(await ids({ after: MARCH, excludeSources: ['chat'] }), ['new'])

  const hits = await store.search({ text: 'heron', filter: { kinds: ['document'], before: MARCH } })
  assert.deepEqual(hits.map((hit) => hit.source), ['old'])
})

test('every option of a query reaches the library', async (t) => {
  const { store } = await open(t)
  const sentences = Array.from({ length: 12 }, (_, i) => `The heron was seen at lake number ${i}.`)
  await store.putDocument({ id: 'lakes', text: sentences.join(' ') })
  await store.putDocument({ id: 'other', text: 'Something else entirely.' })

  const search = (query) => store.search({ text: 'heron', ...query })
  const [cut] = await search({ budget: 60 })
  assert.ok(cut.truncated && cut.text.length <= 60)
  assert.deepEqual(await search({ limit: 0 }), [])
  assert.deepEqual(await search({ perSource: 0 }), [])
  assert.deepEqual(await search({ mode: 'inject', minEvidence: 1.1 }), [])
  assert.deepEqual(await search({ channels: { lexical: false } }), [])
  assert.equal((await search({ recent: 2 })).length, 2)

  const fused = async (fusion) => (await search({ fusion, channels: { recency: false } }))[0].scores.fused
  const close = (actual, expected) => assert.ok(Math.abs(actual - expected) < 1e-9, `${actual} is not ${expected}`)
  close(await fused(undefined), await fused({ kind: 'weighted' }))
  close(await fused({ kind: 'rrf', k: 1, weights: { lexical: 3 } }), 3 / 2)
  close(await fused({ kind: 'weighted', weights: { lexical: 2 } }), 2)
})

test('a budget and a limit can be left open', async (t) => {
  const { store } = await open(t)
  const text = 'The heron was seen at the lake. '.repeat(30).trim()
  await store.putDocuments(Array.from({ length: 20 }, (_, number) => ({ id: `d${number}`, text })))
  const count = async (query) => (await store.search({ text: 'heron', ...query })).length
  assert.ok((await count({})) < 10)
  assert.equal(await count({ budget: null }), 10)
  assert.equal(await count({ budget: null, limit: 15 }), 15)
  assert.equal(await count({ limit: 10_000, budget: null }), 20)
  await assert.rejects(count({ limit: 10_001 }), { code: 'INVALID_INPUT', message: /^invalid query\.limit: / })
})

test('vectors are stored, searched and cleared', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', title: 'Birds', text: '# Nests\n\nThe heron nests in March.' })
  await store.putDocument({ id: 'b', text: 'Invoices are due on Friday.' })
  const pending = await store.pendingVectors(10)
  assert.equal(pending.length, 2)
  assert.deepEqual(pending[0], {
    reference: 'doc:a#0',
    part: 0,
    title: 'Birds',
    heading: 'Nests',
    text: pending[0].text,
    textToEmbed: `Birds\n${pending[0].text}`,
  })
  assert.equal((await store.pendingVectors(1)).length, 1)

  // A view into a larger buffer: only its own numbers count. Changing it after the call changes nothing.
  const vector = new Float32Array([9, 1, 0, 9]).subarray(1, 3)
  const written = store.putVectors('model', [
    { reference: 'doc:a#0', part: 0, vector },
    { reference: 'doc:b#0', vector: new Float32Array([0, 1]) },
  ])
  vector.fill(5)
  await written
  assert.deepEqual(await store.pendingVectors(10), [])

  const spring = { text: 'spring', vector: new Float32Array([2, 0]) }
  assert.equal((await store.search(spring)).length, 2)
  assert.deepEqual(await store.search({ ...spring, mode: 'inject' }), [])
  await store.setMinSimilarity(0.9)
  assert.equal((await store.stats()).vectorMinSimilarity, 0.9)
  const [strict, ...none] = await store.search({ ...spring, mode: 'inject' })
  assert.equal(strict.reference, 'doc:a#0')
  assert.ok(strict.scores.confidence > 0 && none.length === 0)
  await store.setMinSimilarity(null)
  assert.equal(await store.vectorModel(), 'model')
  const [hit, ...others] = await store.search({ ...spring, minSimilarity: 0.9 })
  assert.equal(others.length, 0)
  assert.equal(hit.reference, 'doc:a#0')
  assert.ok(Math.abs(hit.scores.similarity - 1) < 1e-6)

  await store.putVectors('model', [{ reference: 'doc:b#0', vector: new Float32Array(2) }])
  assert.deepEqual(await store.pendingVectors(10), [], 'zeros are stored')
  await assert.rejects(store.search({ text: 'x', vector: new Float32Array(2) }), {
    code: 'INVALID_INPUT',
    message: /^invalid query\.vector: /,
  })

  const stats = await store.stats()
  assert.equal(stats.vectorModel, 'model')
  assert.equal(stats.vectorDimension, 2)
  assert.equal(await store.clearVectors(), 2)
  assert.equal((await store.stats()).vectorModel, undefined)
  assert.equal(await store.vectorModel(), null)
  await assert.rejects(store.setMinSimilarity(0.5), { code: 'INVALID_INPUT', message: /^invalid similarity: / })
})

test('the graph keeps states, events and where facts were found', async (t) => {
  const { store } = await open(t)
  await store.putEntity({ id: 'person:mira', name: 'Mira', kind: 'person', aliases: ['Mi'], attrs: { team: 'core' } })
  await store.declareRelation({ name: 'lives_in', kind: 'state' })
  await store.declareRelation({ name: 'met', kind: 'event', halfLifeDays: 30 })
  assert.deepEqual(await store.relations(), [
    { name: 'lives_in', kind: 'state' },
    { name: 'met', kind: 'event', halfLifeDays: 30 },
  ])

  const { references } = await store.putTurns('standup', [{ role: 'user', text: 'I moved to Quillhaven.' }])
  const moved = new Date(MARCH.getTime() + DAY)
  const lives = { subject: 'person:mira', relation: 'lives_in' }
  const first = { ...lives, object: { kind: 'value', value: 'Port Ellery' }, at: MARCH, weight: 2 }
  const second = {
    ...lives,
    object: { kind: 'entity', id: 'city:quillhaven' },
    at: moved,
    source: { kind: 'item', reference: references[0] },
  }
  const observed = await store.observe([first, second])
  assert.deepEqual(observed, { added: 2, unchanged: 0, entitiesCreated: ['city:quillhaven'], redacted: 0 })
  assert.equal((await store.observe([first])).unchanged, 1)

  const history = await store.history('person:mira', 'lives_in')
  assert.deepEqual(history[0].edge.validTo, moved)
  assert.deepEqual(history[0].observations, [first])
  assert.deepEqual(history[1].observations, [{ ...second, weight: 1 }])

  const [edge, ...others] = await store.neighbors('person:mira')
  assert.equal(others.length, 0)
  assert.deepEqual(edge, {
    subject: 'person:mira',
    subjectName: 'Mira',
    relation: 'lives_in',
    object: { kind: 'entity', id: 'city:quillhaven' },
    objectName: 'city:quillhaven',
    count: 1,
    weight: 1,
    validFrom: moved,
    lastSeen: moved,
  })
  const [before] = await store.neighbors('person:mira', { relation: 'lives_in', at: MARCH, limit: 1 })
  assert.deepEqual(before.object, first.object)
  assert.deepEqual(await store.neighbors('person:mira', { relation: 'met' }), [])

  const item = await store.openItem('entity:person:mira')
  assert.equal(item.kind, 'entity')
  assert.deepEqual(item.entity, await store.entity('person:mira'))
  assert.equal(item.edges.length, 1)

  const [{ observations }] = await store.history('person:mira', 'lives_in')
  assert.equal((await store.deleteObservation(observations[0])).observations, 1)
  await assert.rejects(store.deleteObservation(observations[0]), (error) => {
    assert.deepEqual(error.details, { kind: 'observation', subject: 'person:mira', relation: 'lives_in' })
    return error.code === 'NOT_FOUND'
  })

  const fromSource = { ...lives, relation: 'met', object: { kind: 'value', value: 'Otto' }, source: { kind: 'source', id: 'standup' } }
  await store.observe([fromSource])
  assert.equal((await store.deleteSource('standup')).observations, 2)
})

test('entities are found, linked, merged and deleted', async (t) => {
  const { store } = await open(t)
  await store.putEntity({ id: 'person:mira', name: 'Mira', attrs: { team: 'core' } })
  await store.putEntity({ id: 'person:mv', name: 'Mira Vance', kind: 'person' })
  assert.deepEqual((await store.findEntities('van', 5)).map((entity) => entity.id), ['person:mv'])
  assert.equal((await store.findEntities('mira', 1)).length, 1)
  const page = async (after) => (await store.entities(after, 1)).map((entity) => entity.id)
  assert.deepEqual(await page(null), ['person:mira'])
  assert.deepEqual(await page('person:mira'), ['person:mv'])
  assert.deepEqual(await page('person:mv'), [])

  const text = '🐦 Mira Vance called.'
  const mention = (await store.link(text)).find((mention) => mention.entity === 'person:mv')
  assert.equal(mention.text, 'Mira Vance')
  assert.equal([...text].slice(mention.start, mention.end).join(''), 'Mira Vance')

  await store.merge('person:mira', 'person:mv')
  assert.deepEqual(await store.entity('person:mv'), {
    id: 'person:mira',
    kind: 'person',
    name: 'Mira',
    aliases: ['Mira Vance'],
    attrs: { team: 'core' },
    merged: ['person:mv'],
  })
  await store.unmerge('person:mv')
  assert.equal((await store.entity('person:mv')).name, 'Mira Vance')
  assert.equal((await store.deleteEntity('person:mv')).entities, 1)
})

test('an export can be imported into a new store', async (t) => {
  const { store, directory } = await open(t)
  await store.putDocument({ id: 'a', text: 'The heron nests in March.', time: MARCH })
  await store.putVectors('model', [{ reference: 'doc:a#0', vector: new Float32Array([1, 0]) }])
  await store.putTurns('chat', [{ role: 'user', text: 'Two herons.', time: MARCH, key: 'message-1' }])
  const targets = [{ kind: 'source', id: 'a' }, { kind: 'item', reference: 'turn:chat#0' }]
  await store.putHints(targets.map((target) => ({ target, text: `bird of ${target.kind}` })))
  const file = join(directory, 'export.jsonl')
  await store.export(file)
  const lines = readFileSync(file, 'utf8').trim().split('\n')
  assert.ok(lines.length > 1 && lines.every((line) => typeof JSON.parse(line) === 'object'))
  await assert.rejects(store.export(file), { code: 'IO' })
  if (process.platform !== 'win32') assert.equal(statSync(file).mode & 0o777, 0o600)

  const copy = closing(t, await Store.import(join(directory, 'copy.db'), file))
  assert.deepEqual(await copy.source('a'), await store.source('a'))
  assert.equal((await copy.stats()).vectors, 1)
  assert.deepEqual(await copy.turn('chat', 'message-1'), await store.turn('chat', 'message-1'))
  for (const target of targets) assert.equal(await copy.hint(target), `bird of ${target.kind}`)
  const again = join(directory, 'again.jsonl')
  await copy.export(again)
  assert.equal(readFileSync(again, 'utf8'), readFileSync(file, 'utf8'))
})

test('a turn is recognised by its key', async (t) => {
  const { store } = await open(t)
  const said = (key, text) => ({ role: 'user', text, key })
  const first = await store.putTurns('chat', [said('a', 'Tuesday works.'), said('b', 'Bring the maps.')])
  assert.equal(first.added, 2)
  const edited = await store.putTurns('chat', [said('a', 'Friday works.')])
  assert.deepEqual([edited.added, edited.changed, edited.references], [0, 1, first.references.slice(0, 1)])
  const turn = await store.turn('chat', 'a')
  assert.deepEqual([turn.text, turn.key, turn.reference], ['Friday works.', 'a', first.references[0]])
  assert.equal((await store.search('Friday'))[0].key, 'a')

  const replaced = await store.replaceTurns({ id: 'chat', title: 'Plans' }, [said('a', 'Sunday works.')])
  assert.deepEqual([replaced.changed, replaced.removed, replaced.metadataChanged], [1, 1, true])
  assert.deepEqual((await store.turns('chat')).map(({ text }) => text), ['Sunday works.'])
})

test('hits come with metadata only on request', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'One heron.', metadata: { tags: ['bird'] } })
  await store.putDocument({ id: 'b', text: 'Another heron.' })
  await store.putTurns({ id: 'chat', metadata: { channel: 7 } }, [{ role: 'user', text: 'A heron!', metadata: ['x'] }])
  const of = (hits) => Object.fromEntries(hits.map((hit) => [hit.source, [hit.sourceMetadata, hit.turnMetadata]]))
  const nothing = [undefined, undefined]
  assert.deepEqual(of(await store.search('heron')), { a: nothing, b: nothing, chat: nothing })
  const hits = await store.search({ text: 'heron', metadata: true })
  const expected = { a: [{ tags: ['bird'] }, undefined], b: nothing, chat: [{ channel: 7 }, ['x']] }
  assert.deepEqual(of(hits), expected)
  assert.deepEqual(of((await store.render(hits)).hits), expected)
})

test('recent sources can come from some collections first', async (t) => {
  const { store } = await open(t)
  for (const [day, collection] of ['mira/planner', 'olin', 'tess'].entries()) {
    const time = new Date(MARCH.getTime() + day * DAY)
    await store.putDocument({ id: collection, text: 'x', collection, time })
  }
  const recent = async (recentCollections) =>
    (await store.search({ text: 'nothing', recent: 2, recentCollections })).map((hit) => hit.source)
  assert.deepEqual(await recent(), ['tess', 'olin'])
  assert.deepEqual(await recent(['mira']), ['mira/planner', 'tess'])
})

test('typing finds words by their start, with an index for it', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', title: 'Harbour fair', text: 'It starts on Saturday.' })
  const query = { text: 'harb fai', mode: 'typeahead' }
  await assert.rejects(store.search(query), { code: 'INVALID_INPUT' })
  await store.setTypeahead(true)
  assert.equal((await store.stats()).typeahead, true)
  assert.deepEqual((await store.search(query)).map((hit) => hit.source), ['a'])
  await store.setTypeahead(false)
  await assert.rejects(store.search(query), { code: 'INVALID_INPUT', })
})

test('a backup is a complete copy of a store in use', async (t) => {
  const { store, directory } = await open(t)
  await store.putDocument({ id: 'a', text: 'The heron nests in March.' })
  const path = join(directory, 'backup.db')
  await store.backup(path)
  await store.putDocument({ id: 'b', text: 'Later.' })
  await assert.rejects(store.backup(path), { code: 'IO' })
  const copy = closing(t, await Store.open(path))
  assert.equal((await copy.stats()).documents, 1)
  assert.equal(await store.purge(), true)
})

test('passage sizes belong to the store', async (t) => {
  const { store } = await open(t)
  const text = Array.from({ length: 20 }, (_, i) => `Paragraph ${i} about herons.`).join('\n\n')
  const before = await store.putDocument({ id: 'a', text })
  const sizes = { tail: 10, targetMin: 20, targetMax: 60, max: 100 }
  await store.setPassageSizes(sizes)
  assert.deepEqual((await store.stats()).passageSizes, sizes)
  const after = await store.putDocument({ id: 'b', text })
  assert.ok(after.references.length > before.references.length)
  await store.setPassageSizes({ max: 2000 })
  const { max, targetMax } = (await store.stats()).passageSizes
  assert.ok(max === 2000 && targetMax > 60, 'what is left out gets its default')
  await assert.rejects(store.setPassageSizes({ max: 1 }), { code: 'INVALID_INPUT' })
})

test('stats and languages', async (t) => {
  const { store } = await open(t)
  await store.putDocument({ id: 'a', text: 'Die Rechnungen sind bezahlt.' })
  const { fileBytes, schemaVersion, passageSizes, ...counts } = await store.stats()
  assert.ok(fileBytes > 0 && schemaVersion > 0 && passageSizes.max > 0)
  assert.deepEqual(counts, {
    documents: 1,
    conversations: 0,
    turns: 0,
    passages: 1,
    entities: 0,
    observations: 0,
    edges: 0,
    vectors: 0,
    hints: 0,
    languages: ['auto'],
    detected: [{ language: 'de', passages: 1 }],
    typeahead: false,
  })
  assert.equal((await store.search('Rechnung')).length, 1)
  await assert.rejects(store.setLanguages(['auto', 'de']), { code: 'INVALID_INPUT' })
  await store.setLanguages(['de', 'en'])
  assert.deepEqual((await store.stats()).languages, ['de', 'en'])
  assert.equal((await store.search({ text: 'Rechnung' })).length, 1)
})

test('a question in several phrasings', async (t) => {
  const { store } = await open(t)
  await store.putDocuments([
    { id: 'dentist', text: 'The check-up at the dentist was moved to September.' },
    { id: 'miete', text: 'Die Miete wird am Dritten abgebucht.' },
  ])
  const text = 'Wann muss ich zum Zahnarzt?'
  assert.deepEqual(await store.search(text), [])
  const [hit] = await store.search({ text, phrasings: ['When is the dentist appointment?'] })
  assert.deepEqual([hit.source, hit.phrasing], ['dentist', 1])
  assert.equal((await store.search('Miete'))[0].phrasing, undefined)

  await store.putVectors('toy', [{ reference: 'doc:miete#0', vector: new Float32Array([1, 0]) }])
  const phrasings = ['rent', { text: 'lease', vector: new Float32Array([1, 0]) }]
  const [near] = await store.search({ text: 'alquiler', phrasings })
  assert.deepEqual([near.source, near.phrasing, near.scores.similarity], ['miete', 2, 1])
  assert.ok((await store.render([near], {})).text.includes('Miete'))
  await assert.rejects(store.search({ text: 'x', phrasings: Array(8).fill('y') }), { code: 'INVALID_INPUT' })
})

test('the Sync form of every method does the same', (t) => {
  const directory = folder(t)
  const file = join(directory, 'export.jsonl')
  const store = closing(t, Store.openSync(join(directory, 'memory.db'), { languages: ['en'] }))

  assert.equal(store.putDocumentSync({ id: 'a', text: 'Mira counts herons.' }).added, 1)
  assert.equal(store.putTurnsSync('chat', [{ role: 'user', text: 'Hello.' }]).added, 1)
  assert.equal(store.putDocumentsSync([{ id: 'b', text: 'x' }]).length, 1)
  assert.equal(store.documentSync('b').text, 'x')
  assert.equal(store.turnsSync('chat').length, 1)
  assert.equal(store.deleteSourceSync('b').passages, 1)
  assert.equal(store.sourceSync('a').id, 'a')
  assert.equal(store.sourcesSync({}, 10).length, 2)
  assert.deepEqual(store.collectionsSync({}), [])
  assert.equal(store.searchSync('herons').length, 1)
  assert.equal(store.searchSync({ text: 'herons' }).length, 1)
  assert.equal(store.openItemSync('doc:a#0').kind, 'document')

  assert.equal(store.replaceTurnsSync('chat', [{ role: 'user', text: 'Hello.', key: 'k' }]).unchanged, 1)
  const [{ reference }] = store.turnsSync('chat')
  assert.equal(store.turnSync('chat', 'k').reference, reference)
  store.setTypeaheadSync(true)
  assert.equal(store.searchSync({ text: 'coun her', mode: 'typeahead' }).length, 1)
  const target = { kind: 'source', id: 'a' }
  assert.equal(store.putHintsSync([{ target, text: 'bird census' }]), 1)
  assert.equal(store.hintSync(target), 'bird census')
  assert.equal(store.pendingHintsSync({}, 10).length, 2)
  assert.equal(store.deleteHintsSync([target]).hints, 1)

  assert.equal(store.pendingVectorsSync(10).length, 2)
  store.putVectorsSync('model', [{ reference: 'doc:a#0', vector: new Float32Array([1]) }])
  store.setMinSimilaritySync(0.5)
  assert.equal(store.vectorModelSync(), 'model')
  assert.equal(store.clearVectorsSync(), 1)

  store.putEntitySync({ id: 'mira', name: 'Mira' })
  store.putEntitySync({ id: 'mv', name: 'M. Vance' })
  store.declareRelationSync({ name: 'counts', kind: 'event' })
  assert.equal(store.relationsSync().length, 1)
  const observation = { subject: 'mira', relation: 'counts', object: { kind: 'value', value: 'herons' } }
  assert.equal(store.observeSync([observation]).added, 1)
  assert.equal(store.entitySync('mira').name, 'Mira')
  assert.equal(store.entitiesSync(undefined, 10).length, 2)
  assert.equal(store.findEntitiesSync('mir', 10).length, 1)
  assert.equal(store.linkSync('Ask Mira.').length, 1)
  assert.equal(store.neighborsSync('mira').length, 1)
  const [{ observations }] = store.historySync('mira', 'counts')
  assert.equal(store.deleteObservationSync(observations[0]).observations, 1)
  store.mergeSync('mira', 'mv')
  assert.deepEqual(store.entitySync('mira').merged, ['mv'])
  store.unmergeSync('mv')
  assert.equal(store.deleteEntitySync('mv').entities, 1)

  store.setLanguagesSync(['fr'])
  assert.deepEqual(store.statsSync().languages, ['fr'])
  store.setPassageSizesSync({ max: 2000 })
  store.backupSync(join(directory, 'backup.db'))
  assert.equal(store.purgeSync(), true)
  store.exportSync(file)
  const copy = closing(t, Store.importSync(join(directory, 'copy.db'), file))
  assert.equal(copy.statsSync().documents, 1)
  copy.closeSync()
  assert.equal(store.deleteSourceSync('a').passages, 1)
  assert.equal(store.deleteTurnSync(reference).turns, 1)
  store.closeSync()
  assert.throws(() => store.statsSync(), { code: 'CLOSED' })
})

test('every method has both forms', () => {
  const single = new Set(['constructor', 'embedPending', 'searchReranked'])
  for (const target of [Store, Store.prototype]) {
    const names = Object.getOwnPropertyNames(target).filter((name) => typeof target[name] === 'function')
    for (const name of names.filter((name) => !name.endsWith('Sync') && !single.has(name))) {
      assert.equal(typeof target[`${name}Sync`], 'function', name)
    }
  }
})
