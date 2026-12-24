'use strict'

const { spawn } = require('node:child_process')
const { once } = require('node:events')
const { mkdtempSync, rmSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')

const { Store } = require('..')

/** A folder that is deleted after the test. */
function folder(t) {
  const path = mkdtempSync(join(tmpdir(), 'memoryd-'))
  // Files are also locked for a moment by virus scanners on Windows.
  t.after(() => rmSync(path, { recursive: true, force: true, maxRetries: 5 }))
  return path
}

/** A new store that is closed and deleted after the test. */
async function open(t, options) {
  const directory = folder(t)
  const store = await Store.open(join(directory, 'memory.db'), options)
  // Hooks of a test run in the order they were added, and Windows cannot delete an open file.
  t.after(() => store.close())
  return { store, directory }
}

/**
 * Holds the write lock of a store until the returned function is called. It takes another process: file locks do not
 * apply between two copies of SQLite in the same one.
 */
async function lock(path) {
  const script = `
    const { DatabaseSync } = require('node:sqlite')
    const database = new DatabaseSync(process.argv[1])
    database.exec('BEGIN IMMEDIATE')
    process.stdout.write('locked')
    process.stdin.on('end', () => database.close()).resume()
  `
  const child = spawn(process.execPath, ['-e', script, path], { stdio: ['pipe', 'pipe', 'inherit'] })
  await once(child.stdout, 'data')
  return async () => {
    child.stdin.end()
    await once(child, 'exit')
  }
}

module.exports = { folder, open, lock }
