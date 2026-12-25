'use strict'

const assert = require('node:assert/strict')
const { mkdirSync, mkdtempSync, readFileSync, rmSync, truncateSync, writeFileSync } = require('node:fs')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
const { test } = require('node:test')

const { LocalEmbedder, LocalReranker, MemorydModelsError, download, has, models } = require('..')

/** An empty folder that is deleted after the test. */
function folder(t) {
  const path = mkdtempSync(join(tmpdir(), 'memoryd-models-'))
  t.after(() => rmSync(path, { recursive: true, maxRetries: 5 }))
  return path
}

/** Files that are as large as those of a model, and no model. */
function pretend(path, name) {
  const { bytes } = models().find((model) => model.name === name)
  // The tokenizer of both models in question has this size.
  const tokenizer = 711_396
  mkdirSync(join(path, name))
  for (const [file, size] of [['model.onnx', bytes - tokenizer], ['tokenizer.json', tokenizer]]) {
    writeFileSync(join(path, name, file), '')
    truncateSync(join(path, name, file), size)
  }
}

const fails = (code, details) => (error) => {
  assert.ok(error instanceof MemorydModelsError && error instanceof Error)
  assert.equal(error.name, 'MemorydModelsError')
  assert.equal(error.code, code)
  assert.deepEqual(error.details, details ?? error.details)
  assert.ok(error.message.length > 0)
  return true
}

test('the models have a name, an origin and a size', () => {
  const known = models()
  assert.deepEqual(known.map(({ name }) => name), ['english', 'multilingual', 'compact', 'static', 'reranker'])
  for (const { origin, bytes } of known) assert.ok(/^\S+\/\S+, (converted by \S+, )?(MIT|Apache-2\.0)$/.test(origin) && bytes > 1e6)
  assert.deepEqual(known.filter((model) => !('vectorModel' in model)).map(({ name }) => name), ['reranker'])
})

test('the README lists the same models', () => {
  const readme = readFileSync(join(__dirname, '..', 'README.md'), 'utf8')
  const rows = [...readme.matchAll(/^\| `(\w+)` \|[^|]*\| ([^|]*) \| (\d+) MB \|\r?$/gm)].map(([, ...cells]) => cells)
  const expected = models().map(({ name, origin, bytes }) => [name, origin, String(Math.round(bytes / 1e6))])
  assert.deepEqual(rows, expected)
})

test('a model that is not there is missing and is not downloaded', async (t) => {
  const path = folder(t)
  assert.equal(await has('english', path), false)
  const details = { model: 'english', folder: join(path, 'english') }
  assert.throws(() => new LocalEmbedder('english', { folder: path }), fails('MISSING', details))
  assert.throws(() => new LocalEmbedder(undefined, { folder: path }), fails('MISSING', { model: 'compact', folder: join(path, 'compact') }))
  assert.throws(() => new LocalReranker('reranker', { folder: path }), fails('MISSING'))
  assert.equal(await has('english', path), false)
})

test('a model does only what it is made for', (t) => {
  const path = folder(t)
  const wrong = (model, wanted) => fails('WRONG_KIND', { model, wanted })
  assert.throws(() => new LocalEmbedder('reranker', { folder: path }), wrong('reranker', 'vectors'))
  assert.throws(() => new LocalReranker('static', { folder: path }), wrong('static', 'scores'))
})

test('arguments that make no sense are refused', async (t) => {
  const path = folder(t)
  const invalid = (field) => (error) => fails('INVALID_INPUT')(error) && error.details.field === field
  assert.throws(() => new LocalEmbedder('large'), invalid('model'))
  await assert.rejects(has('large', path), invalid('model'))
  await assert.rejects(download('large', path), invalid('model'))
  for (const value of [-1, 0.5, NaN, Infinity]) {
    assert.throws(() => new LocalEmbedder('english', { folder: path, idle: value }), invalid('idle'))
    assert.throws(() => LocalEmbedder.fromFiles(path, { id: 'own', pooling: 'mean' }, { threads: value }), invalid('threads'))
  }
  assert.throws(() => LocalEmbedder.fromFiles(path, { id: 'own', pooling: 'last' }), invalid('recipe.pooling'))
  assert.throws(() => new LocalEmbedder(1), (error) => !(error instanceof MemorydModelsError))
})

test('a folder of your own is read on first use', async (t) => {
  const recipe = { id: 'own@1', pooling: 'first', beforeQuestion: 'query: ', minSimilarity: 0.4 }
  const path = folder(t)
  const embedder = LocalEmbedder.fromFiles(path, recipe, { idle: null })
  assert.ok(embedder instanceof LocalEmbedder)
  assert.deepEqual([embedder.model, embedder.minSimilarity], ['own@1', 0.4])
  assert.equal(LocalEmbedder.fromFiles('nowhere', { id: 'own@2', pooling: 'mean' }).minSimilarity, null)
  await assert.rejects(embedder.embedQuery('heron'), fails('FILE'))
  await assert.rejects(embedder.embedPassages(['heron']), fails('FILE'))
  assert.equal(embedder.isLoaded(), false)
  for (const name of ['model.onnx', 'tokenizer.json']) writeFileSync(join(path, name), 'no model')
  await assert.rejects(embedder.embedQuery('heron'), fails('RUNTIME'))
  assert.equal(embedder.isLoaded(), false)
  await embedder.unload()
})

test('files with something else in them are an error of the first call', async (t) => {
  const path = folder(t)
  for (const name of ['english', 'reranker']) pretend(path, name)
  assert.equal(await has('english', path), true)
  const embedder = new LocalEmbedder('english', { folder: path })
  assert.equal(embedder.model, models()[0].vectorModel)
  assert.ok(embedder.minSimilarity > 0)
  await assert.rejects(embedder.embedQuery('heron'), fails('FILE'))

  const { score } = new LocalReranker('reranker', { folder: path })
  await assert.rejects(score('heron', ['One heron.']), fails('FILE'))
})

test('a folder that cannot be made is an error of the download', async (t) => {
  const file = join(folder(t), 'file')
  writeFileSync(file, '')
  await assert.rejects(download('static', file), fails('FILE'))
})
