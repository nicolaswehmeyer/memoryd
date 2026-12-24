'use strict'

// Every package in `npm/` is published on its own, and npm includes these files only when `files` lists them.

const { copyFileSync, readdirSync, readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')

const files = ['LICENSE-APACHE', 'LICENSE-MIT', 'THIRD-PARTY-NOTICES']
const root = join(__dirname, '..')

for (const name of readdirSync(join(root, 'npm'))) {
  const folder = join(root, 'npm', name)
  for (const file of files) copyFileSync(join(root, file), join(folder, file))

  const manifest = join(folder, 'package.json')
  const content = JSON.parse(readFileSync(manifest, 'utf8'))
  content.files = [...new Set([...content.files, ...files])]
  writeFileSync(manifest, `${JSON.stringify(content, null, 2)}\n`)
}
