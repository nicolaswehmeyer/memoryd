'use strict'

const assert = require('node:assert/strict')
const { join } = require('node:path')
const { test } = require('node:test')

const { MemoryFiles, MemoryToolError } = require('../integrations/memory-tool')
const { folder, open } = require('./helpers')

const NOTES = '/memories/notes.txt'
const header = (path) =>
  `Here're the files and directories up to 2 levels deep in ${path}, excluding hidden items and node_modules:\n`

test('the commands answer as documented', async (t) => {
  const { store } = await open(t)
  const { execute } = new MemoryFiles(store)
  assert.equal(await execute({ command: 'view', path: '/memories' }), `${header('/memories')}0B\t/memories`)
  assert.equal(
    await execute({ command: 'create', path: NOTES, file_text: 'Hello World\nThis is line two\n' }),
    `File created successfully at: ${NOTES}`,
  )
  const content = `Here's the content of ${NOTES} with line numbers:\n`
  assert.equal(
    await execute({ command: 'view', path: NOTES }),
    `${content}     1\tHello World\n     2\tThis is line two\n     3\t`,
  )
  assert.equal(
    await execute({ command: 'view', path: NOTES, view_range: [2, -1] }),
    `${content}     2\tThis is line two\n     3\t`,
  )
  assert.equal(
    await execute({ command: 'str_replace', path: NOTES, old_str: 'World', new_str: "$& $' Quillhaven" }),
    'The memory file has been edited. Here is the snippet showing the change (with line numbers):\n' +
      "     1\tHello $& $' Quillhaven\n     2\tThis is line two\n     3\t",
  )
  await execute({ command: 'str_replace', path: NOTES, old_str: "$& $' " })
  assert.equal(
    await execute({ command: 'insert', path: NOTES, insert_line: 1, insert_text: 'In between\n' }),
    `The file ${NOTES} has been edited.`,
  )
  await execute({ command: 'insert', path: NOTES, insert_line: 0, insert_text: 'First' })
  await execute({ command: 'insert', path: NOTES, insert_line: 4, insert_text: 'Last' })
  assert.deepEqual((await execute({ command: 'view', path: NOTES })).split('\n').slice(1), [
    '     1\tFirst',
    '     2\tHello Quillhaven',
    '     3\tIn between',
    '     4\tThis is line two',
    '     5\tLast',
    '     6\t',
  ])
  const archived = '/memories/archive/notes.txt'
  assert.equal(
    await execute({ command: 'rename', old_path: NOTES, new_path: archived }),
    `Successfully renamed ${NOTES} to ${archived}`,
  )
  assert.equal(
    await execute({ command: 'delete', path: '/memories/archive/' }),
    'Successfully deleted /memories/archive',
  )
  assert.equal((await store.stats()).documents, 0)
})

test('directories', async (t) => {
  const { store } = await open(t)
  const files = new MemoryFiles(store)
  for (const [path, size] of [
    ['a.md', 5],
    ['sub/b.md', 1536],
    ['sub/deep/c.md', 20480],
    ['.hidden', 1],
    ['node_modules/x', 1],
  ]) {
    await files.create({ path: `/memories/${path}`, file_text: 'x'.repeat(size) })
  }
  assert.equal(
    await files.view({ path: '/memories' }),
    `${header('/memories')}21.5K\t/memories\n5B\t/memories/a.md\n21.5K\t/memories/sub/\n1.5K\t/memories/sub/b.md\n` +
      '20.0K\t/memories/sub/deep/',
  )
  await files.rename({ old_path: '/memories/sub', new_path: '/memories/moved/here' })
  assert.match(await files.view({ path: '/memories/moved/here/deep/c.md' }), /x{100}/)
  await assert.rejects(files.view({ path: '/memories/sub' }), /does not exist/)
  await files.clear()
  assert.equal(await files.view({ path: '/memories' }), `${header('/memories')}0B\t/memories`)
})

test('mistakes are explained and change nothing', async (t) => {
  const { store } = await open(t)
  const files = new MemoryFiles(store)
  await files.create({ path: NOTES, file_text: 'one\ntwo\nthree\n' })
  await files.create({ path: '/memories/dir/a', file_text: '' })
  const state = async () => [await files.view({ path: '/memories' }), await files.view({ path: NOTES })]
  const before = await state()
  for (const [command, message] of [
    [
      { command: 'view', path: '/memories/x' },
      'The path /memories/x does not exist. Please provide a valid path.',
    ],
    [{ command: 'view', path: NOTES, view_range: [3, 1] }, 'Error: Invalid `view_range` parameter: [3,1]'],
    [{ command: 'create', path: NOTES, file_text: '' }, `Error: File ${NOTES} already exists`],
    [{ command: 'create', path: '/memories/dir', file_text: '' }, 'Error: File /memories/dir already exists'],
    [{ command: 'create', path: '/memories', file_text: '' }, 'Error: File /memories already exists'],
    [{ command: 'create', path: `${NOTES}/x`, file_text: '' }, `Error: ${NOTES} is a file, not a directory`],
    [
      { command: 'str_replace', path: '/memories/dir', old_str: 'a', new_str: 'b' },
      'Error: The path /memories/dir does not exist. Please provide a valid path.',
    ],
    [
      { command: 'str_replace', path: NOTES, old_str: 'four', new_str: 'b' },
      `No replacement was performed, old_str \`four\` did not appear verbatim in ${NOTES}.`,
    ],
    [
      { command: 'str_replace', path: NOTES, old_str: 'o', new_str: 'b' },
      'No replacement was performed. Multiple occurrences of old_str `o` in lines: 1, 2. Please ensure it is unique',
    ],
    [
      { command: 'insert', path: '/memories/x', insert_line: 0, insert_text: 'a' },
      'Error: The path /memories/x does not exist',
    ],
    [
      { command: 'insert', path: NOTES, insert_line: 4, insert_text: 'a' },
      'Error: Invalid `insert_line` parameter: 4. It should be within the range of lines of the file: [0, 3]',
    ],
    [{ command: 'delete', path: '/memories/x' }, 'Error: The path /memories/x does not exist'],
    [{ command: 'delete', path: '/memories' }, 'Error: The directory /memories itself cannot be deleted'],
    [
      { command: 'rename', old_path: '/memories/dir/a', new_path: NOTES },
      `Error: The destination ${NOTES} already exists`,
    ],
    [
      { command: 'rename', old_path: '/memories/dir', new_path: '/memories/dir/b' },
      'Error: The destination /memories/dir/b is inside /memories/dir',
    ],
    [
      { command: 'rename', old_path: '/memories', new_path: '/memories/b' },
      'Error: The directory /memories itself cannot be renamed',
    ],
    [{ command: 'undo', path: NOTES }, 'Error: Unknown command: undo'],
    [{ command: 'create', path: NOTES }, 'Error: The command create needs `file_text` of the type string'],
  ]) {
    await assert.rejects(files.execute(command), (error) => {
      assert.ok(error instanceof MemoryToolError)
      assert.equal(error.message, message)
      return true
    })
  }
  assert.deepEqual(await state(), before)
})

test('paths outside the directory are refused', async (t) => {
  const { store } = await open(t)
  const files = new MemoryFiles(store)
  await files.create({ path: NOTES, file_text: 'x' })
  for (const path of [
    '',
    '/',
    'memories/a',
    '/etc/passwd',
    '/memoriesx/a',
    '/memories/../secrets.env',
    '/memories/a/../../b',
    '/memories/./a',
    '/memories//a',
    '/memories/..',
    '/memories/%2e%2e/a',
    '/memories/%2E%2E%2Fa',
    '/memories/..\\a',
    '/memories\\a',
    '/memories/a\0b',
    '/memories/a\nb',
  ]) {
    for (const command of [
      { command: 'view', path },
      { command: 'create', path, file_text: 'x' },
      { command: 'str_replace', path, old_str: 'x', new_str: 'y' },
      { command: 'insert', path, insert_line: 0, insert_text: 'x' },
      { command: 'delete', path },
      { command: 'rename', old_path: path, new_path: '/memories/new' },
      { command: 'rename', old_path: NOTES, new_path: path },
    ]) {
      await assert.rejects(files.execute(command), /^MemoryToolError: Error: The path/)
    }
  }
  assert.equal((await store.stats()).documents, 1)
})

test('files belong to a collection and are searched', async (t) => {
  const { store } = await open(t)
  const path = '/memories/color.md'
  const [noor, bram, odd] = ['noor', 'bram', 'noor:/memories'].map((collection) => new MemoryFiles(store, collection))
  await noor.create({ path, file_text: 'Prefers turquoise' })
  await bram.create({ path, file_text: 'Prefers magenta' })
  await odd.create({ path, file_text: 'Prefers beige' })
  assert.match(await noor.view({ path }), /turquoise/)
  assert.match(await bram.view({ path }), /magenta/)
  const [hit] = await store.search({ text: 'turquoise', filter: { collections: ['noor'] } })
  assert.deepEqual([hit.title, hit.text], ['color.md', 'Prefers turquoise'])
  await noor.clear()
  assert.match(await odd.view({ path }), /beige/)
  assert.deepEqual(await store.search({ text: 'turquoise' }), [])
})

test('edits at the same time are all kept', async (t) => {
  const { store } = await open(t)
  const files = new MemoryFiles(store)
  await files.create({ path: NOTES, file_text: '' })
  const lines = Array.from({ length: 40 }, (_, number) => `line ${number}`)
  await Promise.all(lines.map((insert_text) => files.insert({ path: NOTES, insert_line: 0, insert_text })))
  const { length } = (await files.view({ path: NOTES })).match(/line \d+$/gm)
  assert.equal(length, 40)
})

test('it answers like the file system tool of the Anthropic SDK', async (t) => {
  let sdk
  try {
    sdk = { ...require('@anthropic-ai/sdk/helpers/beta/memory'), ...require('@anthropic-ai/sdk/tools/memory/node') }
  } catch (error) {
    if (error.code !== 'MODULE_NOT_FOUND') throw error
    return t.skip('@anthropic-ai/sdk is not installed: npm install --no-save @anthropic-ai/sdk@1.25.0')
  }
  const { store, directory } = await open(t)
  const ours = sdk.betaMemoryTool(new MemoryFiles(store))
  const theirs = sdk.betaMemoryTool(await sdk.BetaLocalFilesystemMemoryTool.init(join(directory, 'files')))
  for (const command of [
    { command: 'create', path: NOTES, file_text: 'one\ntwo\nthree\nfour\nfive\nsix\n' },
    { command: 'create', path: '/memories/sub/a.md', file_text: 'no newline' },
    { command: 'view', path: NOTES },
    { command: 'view', path: NOTES, view_range: [2, 3] },
    { command: 'str_replace', path: NOTES, old_str: 'four', new_str: '4' },
    { command: 'insert', path: NOTES, insert_line: 6, insert_text: 'seven\n' },
    { command: 'view', path: NOTES },
    { command: 'rename', old_path: '/memories/sub', new_path: '/memories/other' },
    { command: 'view', path: '/memories/other/a.md' },
    { command: 'delete', path: '/memories/other' },
  ]) {
    assert.equal(await ours.run(command), await theirs.run(command), JSON.stringify(command))
  }
  for (const command of [
    { command: 'view', path: '/memories/x' },
    { command: 'create', path: NOTES, file_text: '' },
    { command: 'str_replace', path: NOTES, old_str: 'e', new_str: 'E' },
    { command: 'delete', path: '/memories/x' },
    { command: 'view', path: '/memories/../x' },
  ]) {
    await assert.rejects(async () => theirs.run(command))
    await assert.rejects(async () => ours.run(command))
  }
})
