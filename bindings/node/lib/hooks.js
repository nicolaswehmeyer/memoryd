'use strict'

const { AsyncLocalStorage } = require('node:async_hooks')

/** The stores that wait for the embedder or the reranker the running code is part of, also after an `await` in it. */
const waiting = new AsyncLocalStorage()

/**
 * Lets `close` know when it is called inside a model that the store waits for. The library finds out by the thread, and
 * here the store works on another one, so without this both would wait for each other forever.
 */
function trackHooks(Store, MemorydError) {
  const { close, embedPending, searchReranked } = Store.prototype

  const tracked = (store, hook) => {
    // A store called inside a model of another one keeps that one waiting too.
    const stores = [...(waiting.getStore() ?? []), store]
    return (...args) => waiting.run(stores, hook, ...args)
  }

  Store.prototype.close = function () {
    if (waiting.getStore()?.includes(this)) {
      const message = 'the store cannot be closed from inside one of its own calls'
      return Promise.reject(new MemorydError('CLOSE_IN_CALL', message, {}))
    }
    return close.call(this)
  }

  Store.prototype.embedPending = function (embedder) {
    const { model, embedPassages, embedQuery } = embedder
    if (typeof embedPassages !== 'function') return embedPending.call(this, embedder)
    return embedPending.call(this, { model, embedPassages: tracked(this, embedPassages.bind(embedder)), embedQuery })
  }

  Store.prototype.searchReranked = function (query, reranker, depth) {
    const hook = typeof reranker === 'function' ? tracked(this, reranker) : reranker
    return searchReranked.call(this, query, hook, depth)
  }
}

module.exports = { trackHooks }
