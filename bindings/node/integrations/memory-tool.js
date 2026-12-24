'use strict'

const { UNLIMITED, found } = require('../lib/partitions.js')
const { Queue } = require('../lib/queue.js')

const ROOT = '/memories'
const MAX_LINES = 999_999
const COMMANDS = {
  view: { path: 'string', view_range: 'object' },
  create: { path: 'string', file_text: 'string' },
  str_replace: { path: 'string', old_str: 'string', new_str: 'string' },
  insert: { path: 'string', insert_line: 'number', insert_text: 'string' },
  delete: { path: 'string' },
  rename: { old_path: 'string', new_path: 'string' },
}
const OPTIONAL = ['view_range', 'new_str']

class MemoryToolError extends Error {}
Object.defineProperty(MemoryToolError.prototype, 'name', {
  value: 'MemoryToolError',
  configurable: true,
  writable: true,
})

/** The Python package stores files in the same way, so both can use one store. */
class MemoryFiles {
  #store
  #collection
  // The commands read a file and write it back.
  #commands = new Queue()

  constructor(store, collection = 'memories') {
    this.#store = store
    this.#collection = collection
    // Handed over as a function, for example as `execute` of the Vercel AI SDK.
    this.execute = this.execute.bind(this)
  }

  async execute(command) {
    const name = command.command
    if (!Object.hasOwn(COMMANDS, name)) throw new MemoryToolError(`Error: Unknown command: ${name}`)
    for (const [field, type] of Object.entries(COMMANDS[name])) {
      const value = command[field]
      if (value == null ? !OPTIONAL.includes(field) : typeof value !== type) {
        throw new MemoryToolError(`Error: The command ${name} needs \`${field}\` of the type ${type}`)
      }
    }
    return this[name](command)
  }

  view(command) {
    return this.#commands.run(async () => {
      const path = checked(command.path)
      const file = await this.#file(path)
      if (file !== undefined) return numberedFile(path, file.text, command.view_range)
      const files = await this.#below(path)
      if (files.length === 0 && path !== ROOT) {
        throw new MemoryToolError(`The path ${path} does not exist. Please provide a valid path.`)
      }
      return listing(
        path,
        files.map((file) => ({ parts: this.#path(file).slice(path.length + 1).split('/'), text: file.text })),
      )
    })
  }

  create(command) {
    return this.#commands.run(async () => {
      const path = checked(command.path)
      if (path === ROOT || (await this.#exists(path))) {
        throw new MemoryToolError(`Error: File ${path} already exists`)
      }
      await this.#checkParents(path)
      await this.#store.putDocument(this.#document(path, command.file_text))
      return `File created successfully at: ${path}`
    })
  }

  str_replace(command) {
    return this.#commands.run(async () => {
      const path = checked(command.path)
      const { old_str: before, new_str: after = '' } = command
      const file = await this.#file(path)
      if (file === undefined) {
        throw new MemoryToolError(`Error: The path ${path} does not exist. Please provide a valid path.`)
      }
      const lines = []
      if (before !== '') {
        for (let at = file.text.indexOf(before); at !== -1; at = file.text.indexOf(before, at + 1)) {
          lines.push(file.text.slice(0, at).split('\n').length)
        }
      }
      if (lines.length === 0) {
        throw new MemoryToolError(
          `No replacement was performed, old_str \`${before}\` did not appear verbatim in ${path}.`,
        )
      }
      if (lines.length > 1) {
        throw new MemoryToolError(
          `No replacement was performed. Multiple occurrences of old_str \`${before}\` in lines: ` +
            `${lines.join(', ')}. Please ensure it is unique`,
        )
      }
      // A function, because a string could contain patterns such as `$&`.
      const text = file.text.replace(before, () => after)
      await this.#store.putDocument(this.#document(path, text))
      const first = Math.max(1, lines[0] - 2)
      const last = lines[0] + after.split('\n').length + 1
      return (
        'The memory file has been edited. Here is the snippet showing the change (with line numbers):\n' +
        numbered(text.split('\n').slice(first - 1, last), first)
      )
    })
  }

  insert(command) {
    return this.#commands.run(async () => {
      const path = checked(command.path)
      const { insert_line: line, insert_text: text } = command
      const file = await this.#file(path)
      if (file === undefined) throw new MemoryToolError(`Error: The path ${path} does not exist`)
      const lines = file.text === '' ? [] : withoutLastBreak(file.text).split('\n')
      if (!Number.isInteger(line) || line < 0 || line > lines.length) {
        throw new MemoryToolError(
          `Error: Invalid \`insert_line\` parameter: ${line}. ` +
            `It should be within the range of lines of the file: [0, ${lines.length}]`,
        )
      }
      lines.splice(line, 0, withoutLastBreak(text))
      await this.#store.putDocument(this.#document(path, `${lines.join('\n')}\n`))
      return `The file ${path} has been edited.`
    })
  }

  delete(command) {
    return this.#commands.run(async () => {
      const path = checked(command.path)
      if (path === ROOT) throw new MemoryToolError(`Error: The directory ${ROOT} itself cannot be deleted`)
      for (const file of await this.#atOrBelow(path)) await this.#store.deleteSource(file.id)
      return `Successfully deleted ${path}`
    })
  }

  rename(command) {
    return this.#commands.run(async () => {
      const from = checked(command.old_path)
      const to = checked(command.new_path)
      if (from === ROOT) throw new MemoryToolError(`Error: The directory ${ROOT} itself cannot be renamed`)
      const files = await this.#atOrBelow(from)
      if (to === ROOT || (await this.#exists(to))) {
        throw new MemoryToolError(`Error: The destination ${to} already exists`)
      }
      if (to.startsWith(`${from}/`)) throw new MemoryToolError(`Error: The destination ${to} is inside ${from}`)
      await this.#checkParents(to)
      await this.#store.putDocuments(
        files.map((file) => ({
          ...this.#document(to + this.#path(file).slice(from.length), file.text),
          time: file.time,
        })),
      )
      for (const file of files) await this.#store.deleteSource(file.id)
      return `Successfully renamed ${from} to ${to}`
    })
  }

  clear() {
    return this.#commands.run(async () => {
      for (const file of await this.#below(ROOT)) await this.#store.deleteSource(file.id)
    })
  }

  #document(path, text) {
    return { id: this.#id(path), text, title: path.slice(ROOT.length + 1), collection: this.#collection }
  }

  #id(path) {
    // An encoded collection has no colon, so the first one ends it.
    return `${encodeURIComponent(this.#collection)}:${path}`
  }

  #path(file) {
    return file.id.slice(this.#id('').length)
  }

  #file(path) {
    return found(this.#store.document(this.#id(path)))
  }

  async #below(path) {
    const sources = await this.#store.sources({ collections: [this.#collection] }, UNLIMITED)
    const prefix = this.#id(`${path}/`)
    return Promise.all(sources.filter(({ id }) => id.startsWith(prefix)).map(({ id }) => this.#store.document(id)))
  }

  async #exists(path) {
    return (await this.#file(path)) !== undefined || (await this.#below(path)).length > 0
  }

  async #atOrBelow(path) {
    const file = await this.#file(path)
    const files = file === undefined ? await this.#below(path) : [file]
    if (files.length === 0) throw new MemoryToolError(`Error: The path ${path} does not exist`)
    return files
  }

  async #checkParents(path) {
    for (let parent = dirname(path); parent !== ROOT; parent = dirname(parent)) {
      if ((await this.#file(parent)) !== undefined) {
        throw new MemoryToolError(`Error: ${parent} is a file, not a directory`)
      }
    }
  }
}

function dirname(path) {
  return path.slice(0, path.lastIndexOf('/'))
}

/** The path without a slash at its end. Nothing outside `/memories` has a document, but the model has to know. */
function checked(given) {
  const path = given === '/' ? given : given.replace(/\/$/, '')
  const [empty, root, ...parts] = decode(path).split(/[/\\]/)
  const outside = empty !== '' || root !== ROOT.slice(1) || parts.some((part) => ['', '.', '..'].includes(part))
  if (outside || path.includes('\\')) {
    throw new MemoryToolError(`Error: The path ${path} is not a path inside ${ROOT}`)
  }
  if (/(?! )[\p{C}\p{Z}]/u.test(path)) {
    throw new MemoryToolError(`Error: The path ${JSON.stringify(path)} has characters that cannot be shown`)
  }
  return path
}

function decode(path) {
  return path.replace(/%2e/gi, '.').replace(/%2f/gi, '/').replace(/%5c/gi, '\\')
}

function listing(path, files) {
  const sizes = new Map([[path, 0]])
  const add = (entry, size) => sizes.set(entry, (sizes.get(entry) ?? 0) + size)
  for (const { parts, text } of files) {
    const size = Buffer.byteLength(text)
    add(path, size)
    if (parts.some((part) => part.startsWith('.') || part === 'node_modules')) continue
    for (let depth = 1; depth <= Math.min(parts.length, 2); depth++) {
      add([path, ...parts.slice(0, depth)].join('/') + (depth < parts.length ? '/' : ''), size)
    }
  }
  const entries = [...sizes].sort(([a], [b]) => (a < b ? -1 : 1)).map(([entry, size]) => `${readable(size)}\t${entry}`)
  return (
    `Here're the files and directories up to 2 levels deep in ${path}, ` +
    `excluding hidden items and node_modules:\n${entries.join('\n')}`
  )
}

function numberedFile(path, text, range) {
  const lines = text.split('\n')
  if (lines.length > MAX_LINES) {
    throw new MemoryToolError(`File ${path} exceeds maximum line limit of 999,999 lines.`)
  }
  let [first, last] = [1, lines.length]
  if (range != null) {
    const valid =
      Array.isArray(range) &&
      range.length === 2 &&
      range.every(Number.isInteger) &&
      range[0] >= 1 &&
      (range[1] === -1 || range[1] >= range[0])
    if (!valid) throw new MemoryToolError(`Error: Invalid \`view_range\` parameter: ${JSON.stringify(range)}`)
    first = range[0]
    if (range[1] !== -1) last = range[1]
  }
  return `Here's the content of ${path} with line numbers:\n${numbered(lines.slice(first - 1, last), first)}`
}

function numbered(lines, first) {
  return lines.map((line, index) => `${String(first + index).padStart(6)}\t${line}`).join('\n')
}

function withoutLastBreak(text) {
  return text.endsWith('\n') ? text.slice(0, -1) : text
}

function readable(size) {
  const exponent = size === 0 ? 0 : Math.min(Math.floor(Math.log2(size) / 10), 3)
  return exponent === 0 ? `${size}B` : `${(size / 1024 ** exponent).toFixed(1)}${'KMG'[exponent - 1]}`
}

module.exports = { MemoryFiles, MemoryToolError }
