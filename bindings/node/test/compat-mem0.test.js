'use strict'

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { test } = require('node:test')
const { pathToFileURL } = require('node:url')

const { Store } = require('..')
const { Memory, UnsupportedError } = require('../compat/mem0')
const { closing, folder } = require('./helpers')

const CHAT = [
  { role: 'user', content: "I'm planning a trip. Any recommendations?" },
  { role: 'assistant', content: 'How about the coast? It is quiet in spring.' },
  { role: 'user', content: 'I never liked the coast, but I love mountains.' },
]
const NOOR = { user_id: 'noor' }

function open(t, config) {
  return closing(t, new Memory({ path: join(folder(t), 'memory.db'), ...config }))
}

const texts = ({ results }) => results.map(({ memory }) => memory).sort()

test('the quickstart', async (t) => {
  const memory = open(t)
  const added = await memory.add(CHAT, { userId: 'noor', metadata: { category: 'travel' } })
  assert.deepEqual(
    added.results.map(({ id, ...others }) => others),
    CHAT.map(({ content }) => ({ memory: content, metadata: { event: 'ADD' } })),
  )

  const { results } = await memory.search('Does she love mountains?', { filters: NOOR })
  const [found] = results
  assert.equal(found.id, added.results[2].id)
  assert.equal(found.memory, CHAT[2].content)
  assert.deepEqual(found.metadata, { category: 'travel' })
  assert.equal(found.user_id, 'noor')
  assert.ok(found.score >= 0.1 && found.score <= 1)
  assert.equal(found.updatedAt, undefined)

  const { score, ...item } = found
  assert.deepEqual(await memory.get(found.id), item)
  assert.equal(await memory.get('unknown'), null)

  assert.deepEqual(await memory.update(found.id, 'I prefer deserts.'), { message: 'Memory updated successfully!' })
  const changed = await memory.get(found.id)
  assert.equal(changed.memory, 'I prefer deserts.')
  assert.ok(changed.updatedAt >= changed.createdAt)
  assert.deepEqual(await memory.search('mountains', { filters: NOOR, threshold: 0.2 }), { results: [] })
  const row = { memory_id: found.id, created_at: found.createdAt, is_deleted: 0 }
  assert.deepEqual(await memory.history(found.id), [
    {
      ...row,
      id: 2,
      previous_value: CHAT[2].content,
      new_value: 'I prefer deserts.',
      action: 'UPDATE',
      updated_at: changed.updatedAt,
    },
    { ...row, id: 1, previous_value: null, new_value: CHAT[2].content, action: 'ADD', updated_at: null },
  ])

  assert.deepEqual(await memory.delete(found.id), { message: 'Memory deleted successfully!' })
  assert.deepEqual(await memory.history(found.id), [])
  assert.equal((await memory.getAll({ filters: NOOR })).results.length, 2)
  assert.deepEqual(await memory.deleteAll({ userId: 'noor' }), { message: 'Memories deleted successfully!' })
  assert.deepEqual(await memory.getAll({ filters: NOOR }), { results: [] })
  assert.equal((await (await memory.store()).stats()).documents, 0)
})

test('a question without a common word gets the latest memories', async (t) => {
  const memory = open(t)
  const question = 'What do you know about me?'
  assert.deepEqual(await memory.search(question, { filters: NOOR }), { results: [] })
  await memory.add('I love climbing', { userId: 'noor', metadata: { topic: 'hobbies' } })
  await memory.add('My sister lives in Quillhaven', { userId: 'noor' })
  await memory.add('Bram plays chess', { userId: 'bram' })
  const { results } = await memory.search(question, { filters: NOOR, explain: true })
  assert.deepEqual(
    results.map(({ memory, score }) => [memory, score]),
    [
      ['My sister lives in Quillhaven', 0],
      ['I love climbing', 0],
    ],
  )
  const hobbies = await memory.search(question, { filters: { ...NOOR, topic: 'hobbies' }, topK: 1 })
  assert.deepEqual(texts(hobbies), ['I love climbing'])
  assert.deepEqual(await memory.search(question, { filters: NOOR, threshold: 0.2 }), { results: [] })
})

test('an embedder finds memories by meaning', async (t) => {
  const seen = []
  const embedQuery = (text) => new Float32Array(/red|crimson/i.test(text) ? [1, 0] : [0, 1])
  const embedder = {
    model: 'colours@1',
    embedPassages: async (passages) => {
      seen.push(...passages)
      return passages.map(embedQuery)
    },
    embedQuery: async (text) => embedQuery(text),
  }
  const memory = open(t, { embedder })
  const { results } = await memory.add('The door is crimson', { userId: 'noor' })
  await Promise.all(Array.from({ length: 20 }, (_, number) => memory.add(`Note ${number}`, { userId: 'noor' })))
  assert.equal(seen.length, 21)
  const found = (await memory.search('Anything red?', { filters: NOOR })).results
  assert.deepEqual(
    found.map(({ memory, score }) => [memory, score]),
    [['The door is crimson', 1]],
  )
  await memory.update(results[0].id, 'The door is blue')
  assert.deepEqual(await memory.search('Anything red?', { filters: NOOR }), { results: [] })
})

test('the redaction does not hide memories from their user', async (t) => {
  const memory = open(t, { options: { redaction: (text) => text.replaceAll('noor', '[name]') } })
  await memory.add('One of noor', { userId: 'noor', agentId: 'a' })
  for (const filters of [NOOR, { agent_id: 'a' }, { ...NOOR, agent_id: 'a' }]) {
    const { results } = await memory.getAll({ filters })
    assert.deepEqual(
      results.map(({ memory, user_id }) => [memory, user_id]),
      [['One of [name]', 'noor']],
    )
  }
  await memory.deleteAll({ userId: 'noor' })
  assert.equal((await (await memory.store()).stats()).documents, 0)
})

test('ids scope memories', async (t) => {
  const memory = open(t)
  await memory.add('Noor prefers vegetarian food', { userId: 'noor', agentId: 'diet', runId: 'r1' })
  await memory.add('Noor prefers window seats', { userId: 'noor', agentId: 'travel' })
  await memory.add('Bram prefers aisle seats', { filters: { user_id: 'bram' }, agentId: 'travel' })
  await memory.add('Always confirm preferred dates', { agentId: 'travel' })

  const prefers = async (filters) => {
    const all = texts(await memory.getAll({ filters }))
    assert.deepEqual(texts(await memory.search('preferred', { filters })), all)
    return all
  }
  assert.deepEqual(await prefers(NOOR), ['Noor prefers vegetarian food', 'Noor prefers window seats'])
  assert.deepEqual(await prefers({ ...NOOR, agent_id: 'diet' }), ['Noor prefers vegetarian food'])
  assert.deepEqual(await prefers({ user_id: 'bram', run_id: 'r1' }), [])
  assert.equal((await prefers({ agent_id: 'travel' })).length, 3)
  assert.deepEqual(await prefers({ user_id: 'somebody' }), [])

  await memory.deleteAll({ userId: 'noor', agentId: 'travel' })
  assert.deepEqual(await prefers(NOOR), ['Noor prefers vegetarian food'])
  await memory.deleteAll({ userId: 'noor' })
  assert.equal((await prefers({ agent_id: 'travel' })).length, 2)
})

test('ids with special characters stay apart', async (t) => {
  const memory = open(t)
  const ids = ['a', 'a&user_id=b', 'a%26user_id%3Db', 'a/b', 'A', 'ä', "a'(b)*"]
  for (const id of ids) await memory.add(`The secret of ${id}`, { userId: id })
  for (const id of ids) {
    const filters = { user_id: id }
    assert.deepEqual(texts(await memory.getAll({ filters })), [`The secret of ${id}`])
    assert.deepEqual(texts(await memory.search('secret', { filters })), [`The secret of ${id}`])
  }
  assert.deepEqual(texts(await memory.getAll({ filters: { user_id: 'b' } })), [])
})

test('ids and options are checked', async (t) => {
  const memory = open(t)
  const { results } = await memory.add('One', { userId: ' 7 ', metadata: { user_id: 'bram', topic: 'a' } })
  assert.deepEqual((await memory.getAll({ filters: { user_id: 7 } })).results[0].metadata, { topic: 'a' })
  const id = results[0].id
  const mistakes = [
    [() => memory.add('x', {}), /userId, agentId or runId is required/],
    [() => memory.add('x', { userId: '' }), /Invalid user_id/],
    [() => memory.add('x', { userId: 'a b' }), /whitespace/],
    [() => memory.add(null, { userId: 'a' }), /messages is required/],
    [() => memory.add([], { userId: 'a' }), /cannot be empty/],
    [() => memory.add(' ', { userId: 'a' }), /cannot be empty/],
    [() => memory.add('x', { userId: 'a', expirationDate: '2026-02-30' }), /YYYY-MM-DD/],
    [() => memory.search('x', { userId: 'a' }), /Top-level entity parameters \[userId\]/],
    [() => memory.getAll({ user_id: 'a' }), /Top-level entity parameters/],
    [() => memory.search('x', { filters: { topic: 'a' } }), /filters must contain/],
    [() => memory.search('x', { filters: NOOR, topK: -1 }), /topK/],
    [() => memory.search('x', { filters: NOOR, topK: 1.5 }), /topK/],
    [() => memory.search('x', { filters: NOOR, threshold: 2 }), /threshold/],
    [() => memory.search('x', { filters: { ...NOOR, a: { like: 1 } } }), /operator: like/],
    [() => memory.search('x', { filters: { ...NOOR, a: { in: 1 } } }), /requires an array/],
    [() => memory.search('x', { filters: { ...NOOR, OR: [] } }), /non-empty/],
    [() => memory.deleteAll({}), /reset/],
    [() => memory.update(id, {}), /At least one of/],
    [() => memory.update('unknown', 'x'), /not found/],
    [() => memory.delete('unknown'), /not found/],
  ]
  for (const [call, message] of mistakes) await assert.rejects(call, message)
  assert.equal((await memory.getAll({ filters: { user_id: '7' } })).results.length, 1)
})

test('what needs a model or the platform is refused', async (t) => {
  const memory = open(t)
  const image = { role: 'user', content: { type: 'image_url', image_url: { url: 'https://example.com/a.png' } } }
  for (const call of [
    () => memory.add('x', { userId: 'a', infer: true }),
    () => memory.add('x', { userId: 'a', timestamp: 1 }),
    () => memory.add([image], { userId: 'a' }),
    () => memory.search('x', { filters: NOOR, referenceDate: '2026-01-01' }),
    () => memory.getAll({ filters: { user_id: '*' } }),
  ]) {
    await assert.rejects(call, (error) => error instanceof UnsupportedError && error.code === 'UNSUPPORTED')
  }
  assert.throws(() => Memory.fromConfig({ llm: {}, embedder: {} }), /llm, embedder are not supported/)
  assert.equal((await (await memory.store()).stats()).documents, 0)
})

test('filters', async (t) => {
  const memory = open(t)
  await memory.add('Task a', { userId: 'noor', metadata: { topic: 'work', priority: 5, title: 'The Plan' } })
  await memory.add('Task b', { userId: 'noor', metadata: { topic: 'home', title: 'a plan' } })
  await memory.add('Task c', { userId: 'noor', metadata: { topic: 'work', priority: 9, tags: ['urgent'] } })
  for (const [filters, expected] of [
    [{ topic: 'work' }, 'ac'],
    [{ topic: ['work', 'home'] }, 'abc'],
    [{ topic: { ne: 'work' } }, 'b'],
    [{ topic: { in: ['home'] } }, 'b'],
    [{ topic: { nin: ['home'] } }, 'ac'],
    [{ priority: { gt: 5 } }, 'c'],
    [{ priority: { gte: 5, lt: 9 } }, 'a'],
    [{ priority: { lte: '5' } }, ''],
    [{ priority: '*' }, 'ac'],
    [{ title: { contains: 'Plan' } }, 'a'],
    [{ title: { icontains: 'plan' } }, 'ab'],
    [{ tags: { contains: 'urgent' } }, 'c'],
    [{ AND: [{ topic: 'work' }, { priority: { gte: 9 } }] }, 'c'],
    [{ OR: [{ topic: 'home' }, { priority: 9 }] }, 'bc'],
    [{ NOT: [{ topic: 'home' }, { priority: 9 }] }, 'a'],
    [{ unknown: 1 }, ''],
  ]) {
    const result = [...expected].map((letter) => `Task ${letter}`)
    assert.deepEqual(texts(await memory.getAll({ filters: { ...NOOR, ...filters } })), result)
    assert.deepEqual(texts(await memory.search('task', { filters: { ...NOOR, ...filters } })), result)
  }
})

test('a filter leaves room for what passes it', async (t) => {
  const memory = open(t)
  const message = (content) => ({ role: 'user', content })
  await memory.add(Array.from({ length: 1500 }, (_, number) => message(`Something else ${number}`)), { userId: 'noor' })
  await memory.add(Array(150).fill(message('quartz quartz quartz')), { userId: 'noor', metadata: { rank: 1 } })
  await memory.add('A longer text that mentions quartz only once', { userId: 'noor', metadata: { rank: 2 } })
  const { results } = await memory.search('quartz', { filters: { ...NOOR, rank: { gt: 1 } }, topK: 5 })
  assert.deepEqual(
    results.map(({ metadata }) => metadata),
    [{ rank: 2 }],
  )
})

test('expired memories are hidden', async (t) => {
  const memory = open(t)
  await memory.add('The old offer', { userId: 'noor', expirationDate: '2020-01-01' })
  const { results } = await memory.add('The new offer', { userId: 'noor', expirationDate: '2999-01-01' })
  assert.deepEqual(texts(await memory.search('offer', { filters: NOOR })), ['The new offer'])
  assert.equal((await memory.search('offer', { filters: NOOR, showExpired: true })).results.length, 2)
  assert.equal((await memory.getAll({ filters: NOOR, showExpired: true })).results.length, 2)
  await memory.update(results[0].id, { expirationDate: null })
  assert.equal((await memory.get(results[0].id)).metadata.expiration_date, null)
})

test('an extractor makes the memories and the messages are kept', async (t) => {
  const seen = []
  const memory = open(t, {
    extractor: async (messages) => {
      seen.push(messages)
      return ['Loves mountains', 'Dislikes the coast']
    },
  })
  const { results } = await memory.add([{ role: 'system', content: 'x' }, ...CHAT], { userId: 'noor' })
  assert.deepEqual(seen, [CHAT])
  assert.deepEqual(texts({ results }), ['Dislikes the coast', 'Loves mountains'])
  assert.deepEqual(texts(await memory.search('spring', { filters: NOOR, threshold: 0.2 })), [])

  const store = await memory.store()
  const { metadata } = await store.document(results[0].id)
  assert.deepEqual(
    (await store.turns(metadata._memoryd.messages)).map(({ text }) => text),
    CHAT.map(({ content }) => content),
  )
  await memory.add('Word for word', { userId: 'noor', infer: false })
  assert.deepEqual(await memory.add([{ role: 'system', content: 'x' }], { userId: 'noor' }), { results: [] })
  assert.equal(seen.length, 1)
  for (const { id } of (await memory.getAll({ filters: NOOR })).results) await memory.delete(id)
  await memory.deleteAll({ userId: 'noor' })
  const { documents, conversations } = await store.stats()
  assert.deepEqual([documents, conversations], [0, 0])
})

test('nothing of a user is left after deleting everything', async (t) => {
  const directory = folder(t)
  const path = join(directory, 'memory.db')
  const memory = closing(t, new Memory({ path }))
  const { results } = await memory.add('The word is xylophone', { userId: 'noor-9', agentId: 'helper' })
  await memory.update(results[0].id, 'The word is marimba')
  await memory.deleteAll({ agentId: 'helper' })
  await memory.close()
  const content = readFileSync(path)
  for (const word of ['xylophone', 'marimba', 'noor-9']) assert.ok(!content.includes(word))
})

test('other content of the store is left alone', async (t) => {
  const memory = open(t)
  const store = await memory.store()
  await store.putDocument({ id: 'notes/a.md', text: 'Quartz is a mineral.', collection: 'notes' })
  await store.putTurns('chat', [])
  await memory.add('Noor collects quartz', { userId: 'noor' })
  assert.deepEqual(texts(await memory.search('quartz', { filters: NOOR })), ['Noor collects quartz'])
  assert.equal(await memory.get('notes/a.md'), null)
  assert.equal(await memory.get('chat'), null)
  await assert.rejects(memory.delete('notes/a.md'), /not found/)
  await memory.reset()
  assert.deepEqual(await memory.getAll({ filters: NOOR }), { results: [] })
  assert.equal((await store.stats()).documents, 1)
})

test('changes at the same time are all kept, and none brings a deleted memory back', async (t) => {
  const memory = open(t)
  const { results } = await memory.add('One', { userId: 'noor' })
  const { id } = results[0]
  const numbers = Array.from({ length: 10 }, (_, number) => String(number))
  await Promise.all(numbers.map((number) => memory.update(id, { metadata: { [number]: number } })))
  assert.deepEqual(Object.keys((await memory.get(id)).metadata), numbers)
  await Promise.allSettled([memory.update(id, 'Two'), memory.delete(id), memory.update(id, 'Three')])
  assert.equal(await memory.get(id), null)
})

test('the path can be the first argument, as in Python', async (t) => {
  const path = join(folder(t), 'mem0.db')
  const first = new Memory(path)
  await first.add('Noor plays chess', { userId: 'noor' })
  await first.close()
  const second = closing(t, new Memory(path, { options: { redaction: 'off' } }))
  assert.deepEqual(texts(await second.getAll({ filters: NOOR })), ['Noor plays chess'])
  assert.throws(() => new Memory(path, { llm: {} }), UnsupportedError)
})

test('a store that cannot be opened is reported by the first call', async (t) => {
  const memory = new Memory({ path: folder(t) })
  await assert.rejects(memory.getAll({ filters: NOOR }), { name: 'MemorydError' })
})

test('the redaction of the store applies', async (t) => {
  const memory = open(t, { options: { redaction: (text) => text.replace('hunter2', '[secret]') } })
  const { results } = await memory.add('The password is hunter2', { userId: 'noor' })
  assert.equal(results[0].memory, 'The password is [secret]')
})

test('the store has the same layout as that of the Python package', async (t) => {
  const memory = open(t)
  const { results } = await memory.add('One', { userId: "a'b", runId: 'r/1' })
  const store = await memory.store()
  assert.ok(store instanceof Store)
  const { collection, metadata } = await store.document(results[0].id)
  assert.equal(collection, "mem0/items/user_id=a'b/run_id=r%2F1")
  assert.deepEqual(Object.keys(metadata).sort(), ['_memoryd', 'created_at', 'role', 'updated_at'])
  assert.deepEqual(Object.keys(metadata._memoryd).sort(), ['version', 'versions'])
})

test('the example in the guide prints what it says', (t) => {
  const root = join(__dirname, '..')
  const guide = readFileSync(join(root, '..', '..', 'docs', 'migrating.md'), 'utf8').replaceAll('\r\n', '\n')
  const [, code, expected] = guide.match(/```js\n((?:(?!```).)*?compat\/mem0.*?)```\n\n```text\n(.*?)```/s)
  const directory = folder(t)
  const script = join(directory, 'example.mjs')
  const entry = pathToFileURL(join(root, 'compat', 'mem0.js')).href
  writeFileSync(script, code.replace("'memoryd/compat/mem0'", `'${entry}'`))
  const env = { ...process.env, MEMORYD_STORE: '' }
  assert.equal(execFileSync(process.execPath, [script], { cwd: directory, encoding: 'utf8', env }), expected)
})
