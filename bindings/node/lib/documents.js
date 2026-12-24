'use strict'

// What the interfaces of other libraries share: each keeps its items as documents in collections of its own. The Python
// package does the same, so both can use one store.

const UNLIMITED = Number.MAX_SAFE_INTEGER
/** The highest limit of a search. */
const MAX_LIMIT = 10_000

/** The result of a call, or `undefined` if what it is about does not exist. */
async function found(call) {
  try {
    return await call
  } catch (error) {
    if (error.code === 'NOT_FOUND') return undefined
    throw error
  }
}

/**
 * The best accepted documents, one `{ hit, source }` for each. `accept` has the conditions that a filter cannot express.
 */
async function search(store, query, limit, accept) {
  let accepted = []
  // What was refused, and several passages of one document, can displace something else, so a search that comes back
  // with too little looks as far as it can.
  for (const reach of [Math.min(limit, MAX_LIMIT), MAX_LIMIT]) {
    const filter = { ...query.filter, kinds: ['document'] }
    const hits = await store.search({ ...query, budget: null, limit: reach, perSource: 1, filter })
    accepted = []
    for (const hit of hits) {
      if (accepted.length === limit) break
      // One that was deleted since the search has no source any more.
      const source = await found(store.source(hit.source))
      if (source !== undefined && accept(source)) accepted.push({ hit, source })
    }
    if (accepted.length === limit || hits.length === 0) break
  }
  return accepted
}

/** Deletes everything in a collection and below it. */
async function clear(store, collection) {
  for (const { id } of await store.sources({ collectionPrefixes: [collection] }, UNLIMITED)) {
    await found(store.deleteSource(id))
  }
}

module.exports = { UNLIMITED, clear, found, search }
