import assert from 'node:assert/strict'
import { test } from 'node:test'

import { MemorydError, Store } from 'memoryd'

test('the package can be imported by name from an ES module', () => {
  assert.equal(typeof Store.open, 'function')
  assert.ok(MemorydError.prototype instanceof Error)
})
