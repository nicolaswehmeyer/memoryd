'use strict'

const { Store, __napiBindingTarget, contextLimit, registerErrorClass } = require('./binding.js')
const { trackHooks } = require('./lib/hooks.js')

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

Store.prototype[Symbol.dispose] = Store.prototype.closeSync
Store.prototype[Symbol.asyncDispose] = Store.prototype.close

function forContext(query) {
  const given = typeof query === 'string' ? { text: query } : query
  return { ...given, budget: null, limit: contextLimit(given) }
}

module.exports = { Store, MemorydError, forContext, __napiBindingTarget }
