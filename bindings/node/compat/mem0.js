'use strict'

const { createHash, randomUUID } = require('node:crypto')

const { Store } = require('../index.js')
const { Partitions, found } = require('../lib/partitions.js')
const { Queue } = require('../lib/queue.js')

const ROOT = 'mem0'
/** The three ids as options of the methods and as fields of a filter, in the order in which they name a scope. */
const SCOPES = [
  ['agentId', 'agent_id'],
  ['runId', 'run_id'],
  ['userId', 'user_id'],
]
const FIELDS = SCOPES.map(([, field]) => field)
const TOP_LEVEL = [...FIELDS, 'actor_id', 'role', 'expiration_date', 'created_at', 'updated_at']
const IDENTITY = [...SCOPES.flat(), 'actor_id']

class UnsupportedError extends Error {
  code = 'UNSUPPORTED'
}
Object.defineProperty(UnsupportedError.prototype, 'name', {
  value: 'UnsupportedError',
  configurable: true,
  writable: true,
})

/** A memory is a document with a random id, and a scope is a partition with its ids as labels. */
class Memory {
  #opening
  #extractor
  // An update reads the memory it replaces. Without this, it could undo a deletion.
  #changes = new Queue()

  constructor(config = {}) {
    const { path, extractor, options, ...others } = config
    const unknown = Object.keys(others)
    if (unknown.length > 0) {
      throw new UnsupportedError(
        `the settings ${unknown.join(', ')} are not supported, because memoryd has no model and no other database: ` +
          'pass `path`, and an `extractor` to use a model',
      )
    }
    this.#extractor = extractor
    this.#opening = open(path ?? (process.env.MEMORYD_STORE || 'memory.db'), options)
    // The first call reports a failure. Without a call there would be an unhandled rejection.
    this.#opening.catch(() => {})
  }

  static fromConfig(config) {
    return new Memory(config)
  }

  async store() {
    return (await this.#opening).store
  }

  async add(messages, config = {}) {
    refuse(config, 'timestamp')
    const { extractor, texts } = this.#input(messages, config)
    const scope = scopeOf(
      Object.fromEntries(SCOPES.map(([option, field]) => [field, config[option] ?? config.filters?.[field]])),
    )
    if (Object.keys(scope).length === 0) {
      throw new Error('One of the filters: userId, agentId or runId is required!')
    }
    const common = { ...scope, metadata: withoutIdentity(config.metadata) }
    if (config.expirationDate != null) common.expiration_date = expiration(config.expirationDate)

    const { store, partitions } = await this.#opening
    const partition = partitionOf(scope)
    const entries = partitions.entries(partition, labelsOf(scope))
    const collection = partitions.collection(partition)
    let documents
    if (extractor === undefined || texts.length === 0) {
      documents = texts.map(({ role, content }) => create(content, collection, { ...common, role }))
    } else {
      const memories = await extractor(texts)
      const conversation = {
        id: `${ROOT}/messages/${randomUUID()}`,
        collection: partitions.collection(partition, 'messages'),
        meta: scope,
      }
      const time = new Date()
      await store.putDocuments(entries)
      await store.putTurns(
        conversation,
        texts.map(({ role, content }) => ({ role, text: content, time })),
      )
      documents = memories.map((text) => create(text, collection, { ...common, messages: conversation.id }))
    }
    if (documents.length === 0) return { results: [] }

    const stored = (await store.putDocuments([...entries, ...documents])).slice(entries.length)
    const results = documents.map(async ({ id, text }, index) => ({
      id,
      memory: stored[index].redacted > 0 ? (await store.document(id)).text : text,
      metadata: { event: 'ADD' },
    }))
    return { results: await Promise.all(results) }
  }

  async search(query, config = {}) {
    refuse(config, 'referenceDate')
    refuseIds(config, 'search')
    const { topK = 20, threshold = 0.1, explain = false } = config
    checkTopK(topK)
    if (typeof threshold !== 'number' || Number.isNaN(threshold)) throw new Error('threshold must be a valid number')
    if (threshold < 0 || threshold > 1) {
      throw new Error(`Invalid threshold: ${threshold}. Must be between 0 and 1 (inclusive).`)
    }
    const { scope, accept } = select(config)
    const { store, partitions } = await this.#opening
    const matching = await matchingPartitions(partitions, scope)
    const hits = await partitions.search(query, matching, { limit: topK, minEvidence: threshold, accept })
    const results = hits.map(async ({ hit, source }) => {
      const document = await found(store.document(source.id))
      if (document === undefined) return undefined
      const result = { ...item(document), score: hit.scores.evidence }
      return explain ? { ...result, score_details: { ...hit.scores } } : result
    })
    return { results: (await Promise.all(results)).filter((result) => result !== undefined) }
  }

  async get(memoryId) {
    const document = await this.#document(memoryId)
    return document === undefined ? null : item(document)
  }

  async getAll(config = {}) {
    refuseIds(config, 'getAll')
    const { topK = 20 } = config
    checkTopK(topK)
    const { scope, accept } = select(config)
    const { store, partitions } = await this.#opening
    const sources = await partitions.sources(await matchingPartitions(partitions, scope), { accept })
    const documents = await Promise.all(sources.slice(0, topK).map(({ id }) => found(store.document(id))))
    return { results: documents.filter((document) => document !== undefined).map(item) }
  }

  async update(memoryId, config) {
    const options = typeof config === 'string' ? { text: config } : config
    const text = options.text ?? options.data
    if (text == null && options.metadata == null && options.expirationDate === undefined) {
      throw new Error('At least one of text, metadata, or expirationDate must be provided.')
    }
    const changes = {}
    if (options.expirationDate !== undefined) {
      changes.expiration_date = options.expirationDate === null ? null : expiration(options.expirationDate)
    }
    return this.#changes.run(async () => {
      const { store } = await this.#opening
      const document = await this.#existing(memoryId)
      const record = document.meta
      const now = new Date()
      await store.putDocument({
        ...document,
        text: text ?? document.text,
        time: now,
        meta: {
          ...record,
          ...changes,
          metadata: { ...record.metadata, ...withoutIdentity(options.metadata) },
          updated_at: now.toISOString(),
          version: randomUUID(),
          versions: [...record.versions, version(document)],
        },
      })
      return { message: 'Memory updated successfully!' }
    })
  }

  async delete(memoryId) {
    return this.#changes.run(async () => {
      const { partitions } = await this.#opening
      const { id, meta } = await this.#existing(memoryId)
      await partitions.delete(id)
      await partitions.forgetIfEmpty(partitionOf(meta), labelsOf(meta))
      return { message: 'Memory deleted successfully!' }
    })
  }

  async deleteAll(config = {}) {
    const scope = scopeOf(Object.fromEntries(SCOPES.map(([option, field]) => [field, config[option]])))
    if (Object.keys(scope).length === 0) {
      throw new Error(
        'At least one filter is required to delete all memories. ' +
          'If you want to delete all memories, use the `reset()` method.',
      )
    }
    return this.#changes.run(async () => {
      const { partitions } = await this.#opening
      for (const partition of await matchingPartitions(partitions, scope)) {
        const sources = await partitions.sources([partition], { kinds: ['items', 'messages'] })
        for (const { id } of sources) await partitions.delete(id)
        if (sources.length > 0) await partitions.forgetIfEmpty(partition, labelsOf(sources[0].meta))
      }
      return { message: 'Memories deleted successfully!' }
    })
  }

  async history(memoryId) {
    const document = await this.#document(memoryId)
    if (document === undefined) return []
    const versions = [...document.meta.versions, version(document)]
    const rows = versions.map(({ memory, updated_at }, index) => ({
      id: index + 1,
      memory_id: document.id,
      previous_value: index === 0 ? null : versions[index - 1].memory,
      new_value: memory,
      action: index === 0 ? 'ADD' : 'UPDATE',
      created_at: document.meta.created_at,
      updated_at: index === 0 ? null : updated_at,
      is_deleted: 0,
    }))
    return rows.reverse()
  }

  async reset() {
    await this.#changes.run(async () => (await this.#opening).partitions.clear())
  }

  async close() {
    await (await this.#opening).store.close()
  }

  /** The messages of one `add` with their text, and the extractor to use, if any. */
  #input(messages, { infer }) {
    if (messages == null) {
      throw new Error('messages is required and cannot be undefined or null. Provide a string or array of messages.')
    }
    const list = typeof messages === 'string' ? [{ role: 'user', content: messages }] : messages
    const texts = list
      .filter(({ role, content }) => role !== 'system' && content != null)
      .map((message) => ({ ...message, content: text(message) }))
    if (list.length === 0 || (texts.length > 0 && texts.every(({ content }) => content.trim() === ''))) {
      throw new Error('messages cannot be empty. Provide at least one message with non-empty content.')
    }
    if (infer === true && this.#extractor === undefined) {
      throw new UnsupportedError(
        'infer: true needs a model, and memoryd calls none: pass an `extractor` to the constructor, ' +
          'or leave `infer` out to store the messages as they are',
      )
    }
    return { texts, extractor: infer === false ? undefined : this.#extractor }
  }

  async #document(memoryId) {
    const { store, partitions } = await this.#opening
    let document
    try {
      document = await found(store.document(String(memoryId)))
    } catch (error) {
      if (error.code !== 'SOURCE_KIND_MISMATCH') throw error
    }
    // Anything else in the store is no memory, even if its id is known.
    return document?.collection?.startsWith(partitions.collection('')) ? document : undefined
  }

  async #existing(memoryId) {
    const document = await this.#document(memoryId)
    if (document === undefined) throw new Error(`Memory with ID ${memoryId} not found`)
    return document
  }
}

async function open(path, options) {
  const store = await Store.open(path, options)
  return { store, partitions: new Partitions(store, ROOT, ['items', 'messages']) }
}

function create(text, collection, details) {
  const time = new Date()
  const now = time.toISOString()
  const meta = { ...details, created_at: now, updated_at: now, version: randomUUID(), versions: [] }
  return { id: randomUUID(), text, collection, time, meta }
}

function version({ text, meta }) {
  return { id: meta.version, memory: text, updated_at: meta.updated_at }
}

function item({ id, text, meta }) {
  const metadata = { ...meta.metadata }
  if ('expiration_date' in meta) metadata.expiration_date = meta.expiration_date
  return {
    id,
    memory: text,
    hash: createHash('md5').update(text).digest('hex'),
    createdAt: meta.created_at,
    // As in mem0, a message stored as it is has none before its first change.
    updatedAt: meta.messages !== undefined || meta.versions.length > 0 ? meta.updated_at : undefined,
    metadata,
    ...pick(meta, FIELDS),
  }
}

function pick(object, keys) {
  return Object.fromEntries(keys.filter((key) => key in object).map((key) => [key, object[key]]))
}

function partitionOf(scope) {
  return labelsOf(scope).join('&')
}

function labelsOf(scope) {
  return FIELDS.filter((field) => field in scope).map((field) => `${field}=${encodeURIComponent(scope[field])}`)
}

async function matchingPartitions(partitions, scope) {
  const [first, ...others] = await Promise.all(labelsOf(scope).map((label) => partitions.labelled(label)))
  return [...first].filter((partition) => others.every((labelled) => labelled.has(partition)))
}

function scopeOf(ids) {
  const scope = {}
  for (const [name, value] of Object.entries(ids)) {
    if (value == null) continue
    const id = String(value).trim()
    if (id === '') {
      throw new Error(`Invalid ${name}: cannot be empty or whitespace-only. Provide a valid identifier.`)
    }
    if (/\s/.test(id)) {
      throw new Error(`Invalid ${name}: cannot contain whitespace. Provide a valid identifier without spaces.`)
    }
    scope[name] = id
  }
  return scope
}

/** The scope of a query, and whether a memory in it passes the other filters. */
function select({ filters = {}, showExpired = false }) {
  const scope = scopeOf(pick(filters, FIELDS))
  if (Object.keys(scope).length === 0) {
    throw new Error(
      "filters must contain at least one of: user_id, agent_id, run_id. Example: filters: { user_id: 'u1' }",
    )
  }
  if (Object.values(scope).includes('*')) {
    throw new UnsupportedError("'*' is not supported for user_id, agent_id and run_id: name the scope to search")
  }
  const matches = compile(Object.fromEntries(Object.entries(filters).filter(([key]) => !FIELDS.includes(key))))
  const today = new Date().toISOString().slice(0, 10)
  const accept = ({ meta }) => {
    if (!showExpired && meta.expiration_date != null && meta.expiration_date < today) return false
    return matches({ ...meta.metadata, ...pick(meta, TOP_LEVEL) })
  }
  return { scope, accept }
}

function text({ content }) {
  if (typeof content === 'string') return content
  const parts = Array.isArray(content) ? content : [content]
  if (!parts.every((part) => part?.type === 'text' && typeof part.text === 'string')) {
    throw new UnsupportedError('a message has content that is not text, and only text can be stored')
  }
  return parts.map((part) => part.text).join(' ')
}

function withoutIdentity(metadata) {
  return Object.fromEntries(Object.entries(metadata ?? {}).filter(([key]) => !IDENTITY.includes(key)))
}

function expiration(value) {
  const time = /^\d{4}-\d{2}-\d{2}$/.test(value) ? new Date(`${value}T00:00:00Z`) : new Date(NaN)
  // The constructor turns the 31st of a shorter month into a day of the next one.
  if (Number.isNaN(time.getTime()) || time.toISOString().slice(0, 10) !== value) {
    throw new Error('expirationDate must be a valid date in YYYY-MM-DD format.')
  }
  return value
}

function checkTopK(topK) {
  if (!Number.isInteger(topK)) throw new Error('topK must be a valid integer')
  if (topK < 0) throw new Error(`Invalid topK: ${topK}. Must be a non-negative integer.`)
}

function refuse(config, option) {
  if (config[option] !== undefined) throw new UnsupportedError(`the option \`${option}\` is not supported`)
}

function refuseIds(config, method) {
  const ids = SCOPES.flat().filter((name) => name in config)
  if (ids.length > 0) {
    throw new Error(
      `Top-level entity parameters [${ids.join(', ')}] are not supported in ${method}(). ` +
        "Use filters: { user_id: '...' } instead.",
    )
  }
}

/** The filters of mem0 as a function, so that a mistake in them is noticed before the search. */
function compile(filters) {
  const conditions = Object.entries(filters).map(([key, value]) => condition(key, value))
  return (payload) => conditions.every((matches) => matches(payload))
}

function condition(key, value) {
  if (key === 'AND' || key === 'OR' || key === 'NOT') {
    if (!Array.isArray(value) || value.length === 0) {
      throw new Error(`${key} operator requires a non-empty list of conditions`)
    }
    const parts = value.map(compile)
    if (key === 'AND') return (payload) => parts.every((matches) => matches(payload))
    if (key === 'OR') return (payload) => parts.some((matches) => matches(payload))
    return (payload) => !parts.some((matches) => matches(payload))
  }
  if (value === '*') return (payload) => key in payload
  if (Array.isArray(value)) return condition(key, { in: value })
  if (typeof value !== 'object' || value === null) return condition(key, { eq: value })
  for (const [operator, operand] of Object.entries(value)) {
    if (!Object.hasOwn(COMPARISONS, operator)) throw new Error(`Unsupported metadata filter operator: ${operator}`)
    if ((operator === 'in' || operator === 'nin') && !Array.isArray(operand)) {
      throw new Error(`The operator ${operator} for ${key} requires an array`)
    }
  }
  return (payload) =>
    key in payload &&
    Object.entries(value).every(([operator, operand]) => COMPARISONS[operator](payload[key], operand))
}

const comparable = (value, operand) =>
  typeof value === typeof operand && (typeof value === 'number' || typeof value === 'string')

const contains = (value, operand) =>
  (Array.isArray(value) || (typeof value === 'string' && typeof operand === 'string')) && value.includes(operand)

const lowerCase = (value) => {
  if (Array.isArray(value)) return value.map(lowerCase)
  return typeof value === 'string' ? value.toLowerCase() : value
}

const COMPARISONS = {
  eq: (value, operand) => value === operand,
  ne: (value, operand) => value !== operand,
  gt: (value, operand) => comparable(value, operand) && value > operand,
  gte: (value, operand) => comparable(value, operand) && value >= operand,
  lt: (value, operand) => comparable(value, operand) && value < operand,
  lte: (value, operand) => comparable(value, operand) && value <= operand,
  in: (value, operand) => operand.includes(value),
  nin: (value, operand) => !operand.includes(value),
  contains,
  icontains: (value, operand) => contains(lowerCase(value), lowerCase(operand)),
}

module.exports = { Memory, UnsupportedError }
