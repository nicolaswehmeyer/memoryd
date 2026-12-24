'use strict'

/** Runs one task after the other, for changes that read something and write it back. */
class Queue {
  #last = Promise.resolve()

  run(task) {
    const result = this.#last.then(task)
    this.#last = result.catch(() => {})
    return result
  }
}

module.exports = { Queue }
