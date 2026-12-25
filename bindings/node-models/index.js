'use strict'

const binding = require('./binding.js')

const { LocalEmbedder, __napiBindingTarget, download, has, models, registerErrorClass } = binding

class MemorydModelsError extends Error {
  constructor(code, message, details) {
    super(message)
    this.code = code
    this.details = details
  }
}
Object.defineProperty(MemorydModelsError.prototype, 'name', {
  value: 'MemorydModelsError',
  configurable: true,
  writable: true,
})
registerErrorClass(MemorydModelsError)

class LocalReranker extends binding.LocalReranker {
  constructor(model, options) {
    super(model, options)
    // Handed over as a function, as `searchReranked` of memoryd takes it.
    this.score = this.score.bind(this)
  }
}

module.exports = { LocalEmbedder, LocalReranker, MemorydModelsError, download, has, models, __napiBindingTarget }
