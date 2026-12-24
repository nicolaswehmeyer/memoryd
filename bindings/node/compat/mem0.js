'use strict'

const { createHash, randomUUID } = require('node:crypto')

const { Store } = require('../index.js')
const { UNLIMITED, clear, found, search } = require('../lib/documents.js')
const { Queue } = require('../lib/queue.js')

const ROOT = 'mem0'
/** The three ids as options of the methods and as fields of a filter, in the order of the levels of a collection. */
const SCOPES = [
  ['userId', 'user_id'],
  ['agentId', 'agent_id'],
  ['runId', 'run_id'],
]
const FIELDS = SCOPES.map(([, field]) => field)
/** The field of a record that belongs to this module. The others are what mem0 has beside the text of a memory. */
const STATE = '_memoryd'
const RESERVED = [...SCOPES.flat(), 'actor_id', 'role', 'expiration_date', 'created_at', 'updated_at', STATE]
const THRESHOLD = 0.1

class UnsupportedError extends Error {
  code = 'UNSUPPORTED'
}
Object.defineProperty(UnsupportedError.prototype, 'name', {
  value: 'UnsupportedError',
  configurable: true,
  writable: true,
})

/**
 * A memory is a document with a random id, and its scope is its collection, with a level for each id. The scope is not
 * taken from the metadata, because the redaction of the store could have changed it there.
 */
class Memory {
  #opening
  #extractor
  #embedder
  // An update reads the memory it replaces. Without this, it could undo a deletion.
  #changes = new Queue()
  // One after the other, so that no text is embedded twice.
  #embedding = new Queue()

  constructor(pathOrConfig = {}, settings = {}) {
    const config = typeof pathOrConfig === 'string' ? { ...settings, path: pathOrConfig } : pathOrConfig
    const { path, extractor, embedder, options, ...others } = config
    const unknown = Object.keys(others)
    // The setting of mem0 has the same name and no methods.
    if (embedder !== undefined && typeof embedder.embedPassages !== 'function') unknown.push('embedder')
    if (unknown.length > 0) {
      throw new UnsupportedError(
        `the settings ${unknown.join(', ')} are not supported, because memoryd has no model and no other database: ` +
          'pass `path`, and an `extractor` or an `embedder` to use a model',
      )
    }
    this.#extractor = extractor
    this.#embedder = embedder
    this.#opening = Store.open(path ?? (process.env.MEMORYD_STORE || 'memory.db'), options)
    // The first call reports a failure. Without a call there would be an unhandled rejection.
    this.#opening.catch(() => {})
  }

  static fromConfig(config) {
    return new Memory(config)
  }

  async store() {
    return this.#opening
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
    const common = own(config.metadata)
    if (config.expirationDate != null) common.expiration_date = expiration(config.expirationDate)

    const store = await this.#opening
    const collection = collectionOf('items', scope)
    let documents
    if (extractor === undefined || texts.length === 0) {
      documents = texts.map(({ role, content }) => create(content, collection, { ...common, role }))
    } else {
      const memories = await extractor(texts)
      const conversation = { id: `${ROOT}/messages/${randomUUID()}`, collection: collectionOf('messages', scope) }
      const time = new Date()
      await store.putTurns(
        conversation,
        texts.map(({ role, content }) => ({ role, text: content, time })),
      )
      documents = memories.map((text) => create(text, collection, common, { messages: conversation.id }))
    }

    const stored = await store.putDocuments(documents)
    await this.#embed()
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
    const selection = select(config)
    const vector = await this.#embedder?.embedQuery(query)
    const store = await this.#opening
    const filter = await filterOf(store, 'items', selection)
    const hits =
      filter === undefined
        ? []
        : await search(
            store,
            { text: query, vector, filter, minEvidence: threshold, minSimilarity: threshold },
            topK,
            selection.accept,
          )
    const result = async ({ id }, score, details) => {
      const document = await found(store.document(id))
      if (document === undefined) return undefined
      return { ...item(document), score, ...(explain && { score_details: details }) }
    }
    const results = await Promise.all(
      hits.map(({ hit, source }) => {
        const { fused, evidence, similarity, confidence } = hit.scores
        return result(source, Math.max(evidence ?? 0, similarity ?? 0), {
          fused,
          evidence,
          similarity,
          confidence,
        })
      }),
    )
    if (results.some(defined) || vector !== undefined || threshold > THRESHOLD) {
      return { results: results.filter(defined) }
    }
    const recent = (await this.#select(selection)).slice(0, topK)
    return { results: (await Promise.all(recent.map((source) => result(source, 0, { fused: 0 })))).filter(defined) }
  }

  async get(memoryId) {
    const document = await this.#document(memoryId)
    return document === undefined ? null : item(document)
  }

  async getAll(config = {}) {
    refuseIds(config, 'getAll')
    const { topK = 20 } = config
    checkTopK(topK)
    const store = await this.#opening
    const sources = (await this.#select(select(config))).slice(0, topK)
    const documents = await Promise.all(sources.map(({ id }) => found(store.document(id))))
    return { results: documents.filter(defined).map(item) }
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
    await this.#changes.run(async () => {
      const store = await this.#opening
      const document = await this.#existing(memoryId)
      const record = document.metadata
      const now = new Date()
      await store.putDocument({
        ...document,
        text: text ?? document.text,
        time: now,
        metadata: {
          ...record,
          ...own(options.metadata),
          ...changes,
          updated_at: now.toISOString(),
          [STATE]: {
            ...record[STATE],
            version: randomUUID(),
            versions: [...record[STATE].versions, version(document)],
          },
        },
      })
    })
    await this.#embed()
    return { message: 'Memory updated successfully!' }
  }

  async delete(memoryId) {
    return this.#changes.run(async () => {
      const store = await this.#opening
      const { id } = await this.#existing(memoryId)
      await found(store.deleteSource(id))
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
      const store = await this.#opening
      for (const kind of ['items', 'messages']) {
        const filter = await filterOf(store, kind, { scope })
        const sources = filter === undefined ? [] : await store.sources(filter, UNLIMITED)
        for (const { id } of sources) await found(store.deleteSource(id))
      }
      return { message: 'Memories deleted successfully!' }
    })
  }

  async history(memoryId) {
    const document = await this.#document(memoryId)
    if (document === undefined) return []
    const { created_at, [STATE]: state } = document.metadata
    const versions = [...state.versions, version(document)]
    const rows = versions.map(({ memory, updated_at }, index) => ({
      id: index + 1,
      memory_id: document.id,
      previous_value: index === 0 ? null : versions[index - 1].memory,
      new_value: memory,
      action: index === 0 ? 'ADD' : 'UPDATE',
      created_at,
      updated_at: index === 0 ? null : updated_at,
      is_deleted: 0,
    }))
    return rows.reverse()
  }

  async reset() {
    await this.#changes.run(async () => clear(await this.#opening, ROOT))
  }

  async close() {
    await (await this.#opening).close()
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

  async #embed() {
    if (this.#embedder !== undefined) {
      const store = await this.#opening
      await this.#embedding.run(() => store.embedPending(this.#embedder))
    }
  }

  /** The selected memories, most recently changed first. */
  async #select(selection) {
    const store = await this.#opening
    const filter = await filterOf(store, 'items', selection)
    return filter === undefined ? [] : (await store.sources(filter, UNLIMITED)).filter(selection.accept)
  }

  async #document(memoryId) {
    const store = await this.#opening
    let document
    try {
      document = await found(store.document(String(memoryId)))
    } catch (error) {
      if (error.code !== 'SOURCE_KIND_MISMATCH') throw error
    }
    // Anything else in the store is no memory, even if its id is known.
    return document?.collection?.startsWith(`${ROOT}/items/`) ? document : undefined
  }

  async #existing(memoryId) {
    const document = await this.#document(memoryId)
    if (document === undefined) throw new Error(`Memory with ID ${memoryId} not found`)
    return document
  }
}

const defined = (value) => value !== undefined

function create(text, collection, details, state) {
  const time = new Date()
  const now = time.toISOString()
  const metadata = {
    ...details,
    created_at: now,
    updated_at: now,
    [STATE]: { ...state, version: randomUUID(), versions: [] },
  }
  return { id: randomUUID(), text, collection, time, metadata }
}

function version({ text, metadata }) {
  return { id: metadata[STATE].version, memory: text, updated_at: metadata.updated_at }
}

function item({ id, text, collection, metadata: record }) {
  const metadata = own(record)
  if ('expiration_date' in record) metadata.expiration_date = record.expiration_date
  const { messages, versions } = record[STATE]
  return {
    id,
    memory: text,
    hash: createHash('md5').update(text).digest('hex'),
    createdAt: record.created_at,
    // As in mem0, a message stored as it is has none before its first change.
    updatedAt: messages !== undefined || versions.length > 0 ? record.updated_at : undefined,
    metadata,
    ...scopeIn(collection),
  }
}

function pick(object, keys) {
  return Object.fromEntries(keys.filter((key) => key in object).map((key) => [key, object[key]]))
}

function levelsOf(scope) {
  return FIELDS.filter((field) => field in scope).map((field) => `${field}=${encodeURIComponent(scope[field])}`)
}

function collectionOf(kind, scope) {
  return [ROOT, kind, ...levelsOf(scope)].join('/')
}

/** The scope a collection stands for. */
function scopeIn(collection) {
  const levels = collection.split('/').slice(2)
  return Object.fromEntries(
    levels.map((level) => {
      const end = level.indexOf('=')
      return [level.slice(0, end), decodeURIComponent(level.slice(end + 1))]
    }),
  )
}

/** Lets through what has all the ids of a scope, or `undefined` if there is nothing. */
async function filterOf(store, kind, { scope, metadata }) {
  const named = FIELDS.filter((field) => field in scope)
  // A collection has its levels in a fixed order, so the ids the scope starts with are a prefix of it.
  const first = named.filter((field, index) => field === FIELDS[index])
  const collectionPrefixes = [collectionOf(kind, pick(scope, first))]
  if (first.length === named.length) return { collectionPrefixes, metadata }
  const levels = levelsOf(scope)
  const collections = (await store.collections({ collectionPrefixes }))
    .map(({ name }) => name)
    .filter((name) => levels.every((level) => name.split('/').includes(level)))
  return collections.length > 0 ? { collections, metadata } : undefined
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

/** The scope of a query, the conditions that the store can check itself, and all of them as a function. */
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
  const others = Object.entries(filters).filter(([key]) => !FIELDS.includes(key))
  const matches = compile(Object.fromEntries(others))
  const today = new Date().toISOString().slice(0, 10)
  const accept = ({ metadata, collection }) => {
    if (!showExpired && metadata.expiration_date != null && metadata.expiration_date < today) return false
    return matches({ ...metadata, ...scopeIn(collection) })
  }
  const metadata = Object.fromEntries(others.filter(([, value]) => typeof value === 'string' && value !== '*'))
  return { scope, metadata, accept }
}

function text({ content }) {
  if (typeof content === 'string') return content
  const parts = Array.isArray(content) ? content : [content]
  if (!parts.every((part) => part?.type === 'text' && typeof part.text === 'string')) {
    throw new UnsupportedError('a message has content that is not text, and only text can be stored')
  }
  return parts.map((part) => part.text).join(' ')
}

/** The metadata of the caller without the fields that have another meaning. mem0 overwrites these too. */
function own(metadata) {
  return Object.fromEntries(Object.entries(metadata ?? {}).filter(([key]) => !RESERVED.includes(key)))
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
