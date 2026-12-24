'use strict'

const { createHash } = require('node:crypto')

const UNLIMITED = Number.MAX_SAFE_INTEGER

/**
 * Collections that can be found by label, for the interfaces of other libraries.
 *
 * They ask for everything of a user, and that can be many collections, while memoryd filters by the exact name of one.
 * So every partition is entered under each of its labels, as a document without text. The Python package does the same,
 * so both can use one store. `root` starts the names of all collections, so that nothing else in the store is touched.
 */
class Partitions {
  #store
  #root
  #kinds

  constructor(store, root, kinds = ['items']) {
    this.#store = store
    this.#root = root
    this.#kinds = kinds
  }

  collection(partition, kind = 'items') {
    return `${this.#root}/${kind}/${partition}`
  }

  /** What makes a partition known. Belongs into the transaction that stores its first item. */
  entries(partition, labels) {
    return labels.map((label) => {
      // Both names together could be longer than an id may be.
      const hash = createHash('sha256').update(`${label}:${partition}`).digest('hex')
      return { id: `${this.#root}/labels/${hash}`, text: '', collection: this.#label(label), meta: partition }
    })
  }

  /** The partitions entered under a label. */
  async labelled(label) {
    const entries = await this.#store.sources({ collections: [this.#label(label)] }, UNLIMITED)
    return new Set(entries.map((entry) => entry.meta))
  }

  /** Removes the entries of a partition that has nothing left. */
  async forgetIfEmpty(partition, labels) {
    if (await this.#inUse(partition)) return
    const entries = this.entries(partition, labels)
    for (const { id } of entries) await this.delete(id)
    // Another process can have stored an item since the first look.
    if (await this.#inUse(partition)) await this.#store.putDocuments(entries)
  }

  /** The accepted ones of the first `limit` sources in these partitions, most recently updated first. */
  async sources(partitions, { kinds = ['items'], accept = () => true, limit = UNLIMITED } = {}) {
    const collections = [...partitions].flatMap((partition) => kinds.map((kind) => this.collection(partition, kind)))
    // A filter without collections would let everything through.
    if (collections.length === 0) return []
    return (await this.#store.sources({ collections }, limit)).filter(accept)
  }

  /** The best accepted items in these partitions, one `{ hit, source }` for each. */
  async search(text, partitions, { limit, minEvidence, accept }) {
    const collections = [...partitions].map((partition) => this.collection(partition))
    if (collections.length === 0) return []

    const run = async (excludeSources) => {
      const hits = await this.#store.search({
        text,
        budget: UNLIMITED,
        limit,
        perSource: 1,
        minEvidence,
        filter: { kinds: ['document'], collections, excludeSources },
      })
      // One that was deleted since the search has no source any more.
      const sources = await Promise.all(hits.map((hit) => found(this.#store.source(hit.source))))
      const accepted = hits
        .map((hit, index) => ({ hit, source: sources[index] }))
        .filter(({ source }) => source !== undefined && accept(source))
      return { accepted, complete: accepted.length === hits.length }
    }

    const { accepted, complete } = await run([])
    if (complete) return accepted
    // What was refused has displaced something else. Leaving it out beforehand means reading all metadata.
    const refused = await this.sources(partitions, { accept: (source) => !accept(source) })
    return (await run(refused.map((source) => source.id))).accepted
  }

  /** Deletes a source if it is still there. */
  async delete(id) {
    await found(this.#store.deleteSource(id))
  }

  /** Deletes everything in all partitions. */
  async clear() {
    for (const { id, collection } of await this.#store.sources({}, UNLIMITED)) {
      if (collection?.startsWith(`${this.#root}/`)) await this.delete(id)
    }
  }

  #label(label) {
    return `${this.#root}/labels/${label}`
  }

  async #inUse(partition) {
    return (await this.sources([partition], { kinds: this.#kinds, limit: 1 })).length > 0
  }
}

/** The result of a call, or `undefined` if what it is about does not exist. */
async function found(call) {
  try {
    return await call
  } catch (error) {
    if (error.code === 'NOT_FOUND') return undefined
    throw error
  }
}

module.exports = { Partitions, UNLIMITED, found }
