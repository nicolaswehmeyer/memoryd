'use strict'

const assert = require('node:assert/strict')
const { spawn } = require('node:child_process')
const { once } = require('node:events')
const { mkdtempSync, readdirSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')

const { Store } = require('..')

const steps = new WeakMap()

/** Runs a step after the test, the last one first. The hooks of a test itself run in the order they were added. */
function defer(t, step) {
  if (!steps.has(t)) {
    steps.set(t, [])
    t.after(async () => {
      for (const step of steps.get(t).reverse()) await step()
    })
  }
  steps.get(t).push(step)
}

/**
 * A folder that is deleted after the test. All stores in it have to be closed by then. Only Windows refuses to delete an
 * open file, so this looks for the log that SQLite keeps next to a store until its last user closes it.
 */
function folder(t) {
  const path = mkdtempSync(join(tmpdir(), 'memoryd-'))
  defer(t, () => {
    const open = readdirSync(path).filter((name) => name.endsWith('-wal'))
    assert.deepEqual(open, [], 'the test has left a store open')
    // A virus scanner can hold a file for a moment.
    rmSync(path, { recursive: true, maxRetries: 5 })
  })
  return path
}

/** Closes a store after the test, also when the test fails. It may have closed the store itself. */
function closing(t, store) {
  defer(t, () => store.close())
  return store
}

/** A new store in a folder of its own. */
async function open(t, options) {
  const directory = folder(t)
  const store = closing(t, await Store.open(join(directory, 'memory.db'), options))
  return { store, directory }
}

/**
 * Holds the write lock of a store until the returned function is called. It takes another process: file locks do not
 * apply between two copies of SQLite in the same one.
 */
async function lock(t, path) {
  const script = `
    const { DatabaseSync } = require('node:sqlite')
    const database = new DatabaseSync(process.argv[1])
    database.exec('BEGIN IMMEDIATE')
    process.stdout.write('locked')
    process.stdin.on('end', () => database.close()).resume()
  `
  const child = spawn(process.execPath, ['-e', script, path], { stdio: ['pipe', 'pipe', 'inherit'] })
  const exit = once(child, 'exit')
  const unlock = async () => {
    child.stdin.end()
    await exit
  }
  defer(t, unlock)
  await once(child.stdout, 'data')
  return unlock
}

module.exports = { closing, defer, folder, lock, open }
