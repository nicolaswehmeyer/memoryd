'use strict'

const { AsyncLocalStorage } = require('node:async_hooks')

/**
 * The stores and workers that wait for the embedder or the reranker the running code is part of, also after an `await`
 * in it.
 */
const waiting = new AsyncLocalStorage()

const isWaiting = (object) => waiting.getStore()?.includes(object) ?? false

/** A function of the caller for which these objects wait. */
const tracked = (objects, hook) => (...args) => waiting.run(objects, hook, ...args)

/** The stores of a call, with those that wait for the model it is made in. A model can call another store. */
const inside = (stores) => [...(waiting.getStore() ?? []), ...stores]

/** An embedder with the same methods, of which the one that is called for a store is tracked. */
function trackedEmbedder(embedder, objects) {
  const { model, minSimilarity, embedPassages, embedQuery } = embedder
  if (typeof embedPassages !== 'function') return embedder
  return { model, minSimilarity, embedPassages: tracked(objects, embedPassages.bind(embedder)), embedQuery }
}

const trackedReranker = (reranker, stores) =>
  typeof reranker === 'function' ? tracked(inside(stores), reranker) : reranker

/**
 * Lets `close` know when it is called inside a model that the store waits for. The library finds out by the thread, and
 * here the store works on another one, so without this both would wait for each other forever.
 */
function trackHooks(Store, MemorydError) {
  const { close, embedPending, searchReranked } = Store.prototype

  Store.prototype.close = function () {
    if (isWaiting(this)) {
      const message = 'the store cannot be closed from inside one of its own calls'
      return Promise.reject(new MemorydError('CLOSE_IN_CALL', message, {}))
    }
    return close.call(this)
  }

  Store.prototype.embedPending = function (embedder) {
    return embedPending.call(this, trackedEmbedder(embedder, inside([this])))
  }

  Store.prototype.searchReranked = function (query, reranker, depth) {
    return searchReranked.call(this, query, trackedReranker(reranker, [this]), depth)
  }
}

/** The same for the stores of a federation, any of which its reranker could close. */
function trackFederation(Native) {
  return class Federation extends Native {
    #stores

    constructor(stores, statistics) {
      super(stores, statistics)
      this.#stores = Object.values(stores)
    }

    searchReranked(query, reranker, depth) {
      return super.searchReranked(query, trackedReranker(reranker, this.#stores), depth)
    }
  }
}

/** The same for a worker, which its embedder could stop as well. */
function trackWorker(Native) {
  const { stop } = Native.prototype
  /** The workers of each store, so that one nobody has kept works on as long as its store is there. */
  const ofStore = new WeakMap()
  const siblings = new WeakMap()

  // Node-API makes static methods read-only, so this stands in for the class. Its workers are instances of both.
  function EmbeddingWorker() {
    throw new TypeError('a worker is made by EmbeddingWorker.start')
  }
  EmbeddingWorker.prototype = Native.prototype
  EmbeddingWorker.prototype.constructor = EmbeddingWorker

  EmbeddingWorker.start = (store, embedder, options) => {
    const objects = [store]
    const worker = Native.start(store, trackedEmbedder(embedder, objects), options)
    // Its thread needs the event loop to call the embedder, so that has not happened yet.
    objects.push(worker)
    const workers = ofStore.get(store) ?? new Set()
    ofStore.set(store, workers.add(worker))
    siblings.set(worker, workers)
    return worker
  }

  EmbeddingWorker.prototype.stop = function () {
    siblings.get(this)?.delete(this)
    const stopped = stop.call(this)
    // The thread cannot end before the embedder that is running has.
    return isWaiting(this) ? Promise.resolve(this.status()) : stopped
  }

  return EmbeddingWorker
}

module.exports = { trackFederation, trackHooks, trackWorker }
