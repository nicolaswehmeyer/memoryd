'use strict'

const binding = require('./binding.js')
const { trackFederation, trackHooks, trackWorker } = require('./lib/hooks.js')

const { Store, __napiBindingTarget, contextLimit, registerErrorClass } = binding

class MemorydError extends Error {
  constructor(code, message, details) {
    super(message)
    this.code = code
    this.details = details
  }
}
Object.defineProperty(MemorydError.prototype, 'name', { value: 'MemorydError', configurable: true, writable: true })
registerErrorClass(MemorydError)

trackHooks(Store, MemorydError)
const EmbeddingWorker = trackWorker(binding.EmbeddingWorker)
const Federation = trackFederation(binding.Federation)

Store.prototype[Symbol.dispose] = Store.prototype.closeSync
Store.prototype[Symbol.asyncDispose] = Store.prototype.close
EmbeddingWorker.prototype[Symbol.asyncDispose] = EmbeddingWorker.prototype.stop

function forContext(query) {
  const given = typeof query === 'string' ? { text: query } : query
  return { ...given, budget: null, limit: contextLimit(given) }
}

module.exports = { Store, Federation, EmbeddingWorker, MemorydError, forContext, __napiBindingTarget }
