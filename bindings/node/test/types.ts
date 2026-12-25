// Only type-checked, never run.
import { EmbeddingWorker, Federation, MemorydError, Store, forContext } from 'memoryd'
import type { Context, Document, Embedder, ErrorCode, FactObject, Hit, Item, Language, Observation, Options, Origin, Query, Reranker, SourceInfo, Statistics, WorkerStatus } from 'memoryd'

const options: Options = {
  languages: ['auto'] satisfies Language[],
  redaction: (text) => text.replaceAll('secret', '[secret]'),
  busyTimeout: 500,
  embedHints: true,
  tuning: { passages: { max: 2000 }, askGate: 0.4, minPrefixChars: null, minPartChars: null },
}

export async function example(path: string): Promise<Hit[]> {
  await using store = await Store.open(path, options)
  await store.putDocument({ id: 'a', text: 'x', time: new Date(), metadata: { any: ['json'] } })
  await store.putTurns('chat', [{ role: 'user', text: 'x' }])
  const { references } = await store.putTurns({ id: 'chat', title: 'Chat' }, [])

  const object: FactObject = { kind: 'value', value: 'x' }
  const observation: Observation = { subject: 'a', relation: 'b', object }
  await store.observe([observation, { ...observation, source: { kind: 'item', reference: references[0]! } }])
  await store.putVectors('model', [{ reference: 'doc:a#0', vector: new Float32Array(3) }])

  const copy: Document = await store.document('a')
  await store.putDocuments([copy])
  const { max }: { max: number } = (await store.stats()).passageSizes
  await store.setPassageSizes({ max: max * 2 })
  for (let page = await store.entities(null, 10); page.length > 0; page = await store.entities(page.at(-1)!.id, 10));

  const query: Query = { text: 'x', mode: 'inject', fusion: { kind: 'rrf', k: 10 }, filter: { kinds: ['turn'], metadata: { a: 1 } }, budget: null, phrasings: ['y', { text: 'z', vector: new Float32Array(3) }] }
  return store.search(query)
}

export function describe(item: Item): string {
  switch (item.kind) {
    case 'document':
      return item.passage.text
    case 'turn':
      return `${item.turn.role}: ${item.turn.text}`
    case 'entity':
      return item.entity.name
  }
}

export function read(store: Store): SourceInfo | undefined {
  try {
    return store.sourceSync('a')
  } catch (error) {
    if (error instanceof MemorydError && error.code === 'NOT_FOUND') return undefined
    throw error
  }
}

const embedder: Embedder = {
  model: 'letters@1',
  embedPassages: async (texts) => texts.map((text) => new Float32Array([text.length])),
  embedQuery: (text) => new Float32Array([text.length]),
}
const reranker: Reranker = (query, passages) => passages.map((passage) => passage.length - query.length)

export async function hybrid(store: Store): Promise<Hit[]> {
  const embedded: number = await store.embedPending(embedder)
  const vector = await embedder.embedQuery('x')
  return store.searchReranked({ text: 'x', vector }, reranker, embedded)
}

export async function prompt(store: Store): Promise<string> {
  const context: Context = await store.render(await store.search(forContext('x')), { references: true, budget: null })
  return context.text + store.contextSync('x').text
}

export async function hints(store: Store): Promise<string | null> {
  const target: Origin = { kind: 'source', id: 'a' }
  const changed: number = await store.putHints([{ target, text: 'x' }])
  for (const { reference } of await store.pendingHints({}, changed)) {
    store.putHintsSync([{ target: { kind: 'item', reference }, text: '' }])
  }
  return store.hint(target)
}

export async function several(own: Store, team: Store, statistics?: Statistics): Promise<Array<string | undefined>> {
  const stores = new Federation({ own, team }, statistics ?? 'separate')
  const hits = await stores.searchReranked({ text: 'x', mode: 'typeahead', metadata: true, recentCollections: ['a'] }, reranker, 5)
  await stores.render(hits)
  return hits.map((hit) => hit.store ?? hit.key)
}

export async function background(store: Store): Promise<WorkerStatus> {
  await using worker = EmbeddingWorker.start(store, { ...embedder, minSimilarity: 0.5 }, { delay: 10 })
  await worker.waitUntilIdle(1000)
  return worker.stop()
}

export const code: ErrorCode = 'BUSY'

// @ts-expect-error A mode is one of three strings.
export const wrongMode: Query = { text: 'x', mode: 'guess' }
// @ts-expect-error The text is required.
export const noText: Query = {}
// @ts-expect-error A vector is a Float32Array.
export const wrongVector: Query = { text: 'x', vector: [1, 2] }
