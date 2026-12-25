import assert from 'node:assert/strict'
import { test } from 'node:test'

import { EmbeddingWorker, Federation, MemorydError, Store } from 'memoryd'
import { Memory, UnsupportedError } from 'memoryd/compat/mem0'
import { MemoryFiles, MemoryToolError } from 'memoryd/integrations/memory-tool'

test('the package can be imported by name from an ES module', () => {
  assert.equal(typeof Store.open, 'function')
  assert.equal(typeof EmbeddingWorker.start, 'function')
  assert.equal(Federation.name, 'Federation')
  for (const type of [MemorydError, UnsupportedError, MemoryToolError]) assert.ok(type.prototype instanceof Error)
  assert.equal(typeof Memory.fromConfig, 'function')
  assert.equal(typeof MemoryFiles, 'function')
})
