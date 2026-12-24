'use strict'

// Runs the same calls against mem0 itself, with a stubbed model, and compares the shapes of what comes back. It is
// skipped unless mem0ai is installed: npm install --no-save mem0ai@3.3.1

const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { join } = require('node:path')
const { test } = require('node:test')

const { Memory } = require('../compat/mem0')
const { closing, folder } = require('./helpers')

const CHAT = [
  { role: 'user', content: "Hi, I'm Noor. I love climbing and chess." },
  { role: 'assistant', content: "Hey Noor! I'll remember your hobbies." },
]
const FACTS = ['Name is Noor', 'Enjoys climbing and chess']
const NOOR = { user_id: 'noor' }
const DIMENSION = 256

/** Words as dimensions, so that texts with common words are similar. */
function embed(text) {
  const vector = Array(DIMENSION).fill(0.01)
  for (const word of text.toLowerCase().match(/\w+/g) ?? []) {
    vector[createHash('sha256').update(word).digest().readUInt32BE() % DIMENSION] += 1
  }
  return vector
}

/** mem0 with stubs, or undefined if it is not installed. */
function upstream(directory) {
  // Read when the package is loaded.
  process.env.MEM0_TELEMETRY = 'false'
  process.env.MEM0_DIR = directory
  let mem0
  try {
    mem0 = require('mem0ai/oss')
  } catch (error) {
    if (error.code === 'MODULE_NOT_FOUND') return undefined
    throw error
  }
  const openai = { provider: 'openai', config: { apiKey: 'unused' } }
  const memory = new mem0.Memory({
    embedder: { ...openai, config: { ...openai.config, embeddingDims: DIMENSION } },
    llm: openai,
    vectorStore: {
      provider: 'memory',
      config: { collectionName: 'test', dimension: DIMENSION, dbPath: join(directory, 'vectors.db') },
    },
    historyDbPath: join(directory, 'history.db'),
  })
  memory.embedder = { embed: async (text) => embed(text), embedBatch: async (texts) => texts.map(embed) }
  memory.llm = { generateResponse: async () => JSON.stringify({ memory: FACTS.map((text) => ({ text })) }) }
  return memory
}

/** Keys and types without values. Lists have no common order, so the shapes in them are sorted. */
function shape(value) {
  if (Array.isArray(value)) return [...new Set(value.map((part) => JSON.stringify(shape(part))))].sort()
  if (value === null || typeof value !== 'object') return value === null ? 'null' : typeof value
  return Object.fromEntries(
    Object.keys(value)
      .sort()
      .map((key) => [key, shape(value[key])]),
  )
}

/** Without the results after the first, because the two do not find equally many. */
const best = ({ results }) => ({ results: results.slice(0, 1) })

async function record(memory) {
  const calls = {}
  calls.add = await memory.add(CHAT, {
    userId: 'noor',
    agentId: 'helper',
    metadata: { topic: 'hobbies' },
    infer: false,
  })
  const { id } = calls.add.results[0]
  calls.addWithExtraction = await memory.add(CHAT, { userId: 'bram' })
  calls.addWithRun = await memory.add('Call back', { runId: 'r1', infer: false, expirationDate: '2999-01-01' })
  calls.search = best(await memory.search('climbing chess', { filters: { ...NOOR, topic: 'hobbies' } }))
  calls.searchExtracted = best(await memory.search('climbing chess', { filters: { user_id: 'bram' } }))
  calls.searchNobody = await memory.search('climbing', { filters: { user_id: 'nobody' } })
  calls.get = await memory.get(id)
  calls.getUnknown = await memory.get('00000000-0000-0000-0000-000000000000')
  calls.getAll = await memory.getAll({ filters: { agent_id: 'helper' } })
  calls.getAllOfRun = await memory.getAll({ filters: { run_id: 'r1' } })
  calls.update = await memory.update(id, 'I love sailing')
  calls.updateMetadata = await memory.update(id, { metadata: { more: 1 } })
  calls.getChanged = await memory.get(id)
  calls.history = await memory.history(id)
  calls.actions = Object.fromEntries((await memory.history(id)).map(({ action }, index) => [`${index} ${action}`, 0]))
  calls.delete = await memory.delete(id)
  calls.deleteAll = await memory.deleteAll({ userId: 'noor' })
  calls.getAllDeleted = await memory.getAll({ filters: NOOR })
  calls.reset = await memory.reset()
  return calls
}

test('the same calls return the same shapes as in mem0', async (t) => {
  const directory = folder(t)
  const reference = upstream(directory)
  if (reference === undefined) return t.skip('mem0ai is not installed')
  const expected = await record(reference)
  assert.ok(expected.search.results.length > 0 && expected.addWithExtraction.results.length > 0)

  const memory = closing(t, new Memory({ path: join(directory, 'memory.db'), extractor: () => FACTS }))
  const actual = await record(memory)
  for (const name of Object.keys(expected)) assert.deepEqual(shape(actual[name]), shape(expected[name]), name)
})
