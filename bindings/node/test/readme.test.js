'use strict'

const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')
const { test } = require('node:test')
const { pathToFileURL } = require('node:url')

const { folder } = require('./helpers')

test('the quickstart prints what the README says', (t) => {
  const root = join(__dirname, '..')
  const readme = readFileSync(join(root, 'README.md'), 'utf8').replaceAll('\r\n', '\n')
  const [, code, expected] = readme.match(/```js\n(.*?)```.*?```text\n(.*?)```/s)
  const directory = folder(t)
  const script = join(directory, 'quickstart.mjs')
  const entry = pathToFileURL(join(root, 'index.js')).href
  writeFileSync(script, code.replace("from 'memoryd'", `from '${entry}'`))
  assert.equal(execFileSync(process.execPath, [script], { cwd: directory, encoding: 'utf8' }), expected)
})
