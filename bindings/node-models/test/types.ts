// Only type-checked, never run.
import { LocalEmbedder, LocalReranker, MemorydModelsError, download, has, models } from 'memoryd-models'
import type { ErrorCode, Model, ModelInfo, Options, Recipe } from 'memoryd-models'

import type { Embedder, Reranker } from '../../node/index.js'

const options: Options = { folder: 'models', threads: 2, idle: null }

/** What this package makes is what the package memoryd takes. */
export const embedder: Embedder = new LocalEmbedder('multilingual', options)
export const reranker: Reranker = new LocalReranker('reranker', { idle: 1000 }).score

const recipe: Recipe = { id: 'own@1', pooling: 'mean', beforeQuestion: 'query: ', minSimilarity: null }
export const own: Embedder = LocalEmbedder.fromFiles('own-model', recipe, { threads: 1 })

export async function fetchAll(): Promise<Array<ModelInfo>> {
  for (const { name } of models()) if (!(await has(name))) await download(name, 'models')
  return models()
}

export function why(error: unknown): ErrorCode | undefined {
  return error instanceof MemorydModelsError ? error.code : undefined
}

// @ts-expect-error A model this package does not know.
export const unknown: Model = 'large'
// @ts-expect-error A vector is made from text.
export const wrongText = new LocalEmbedder('english').embedQuery(1)
