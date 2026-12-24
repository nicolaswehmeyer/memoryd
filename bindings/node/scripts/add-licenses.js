'use strict'

// Every package in `npm/` is published on its own, and npm includes these files only when `files` lists them.

const { copyFileSync, readdirSync, readFileSync, writeFileSync } = require('node:fs')
const { join } = require('node:path')

const licenses = ['LICENSE-APACHE', 'LICENSE-MIT']
const root = join(__dirname, '..')

for (const name of readdirSync(join(root, 'npm'))) {
  const folder = join(root, 'npm', name)
  for (const license of licenses) copyFileSync(join(root, license), join(folder, license))

  const manifest = join(folder, 'package.json')
  const content = JSON.parse(readFileSync(manifest, 'utf8'))
  content.files = [...new Set([...content.files, ...licenses])]
  writeFileSync(manifest, `${JSON.stringify(content, null, 2)}\n`)
}
