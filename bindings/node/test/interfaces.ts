// Only type-checked, never run.
import type { Embedder, Store } from 'memoryd'
import { Memory, UnsupportedError } from 'memoryd/compat/mem0'
import type { MemoryItem, SearchResult, TextMessage } from 'memoryd/compat/mem0'
import { MemoryFiles, MemoryToolError } from 'memoryd/integrations/memory-tool'

export async function quickstart(embedder: Embedder): Promise<MemoryItem | null> {
  const extractor = async (messages: Array<TextMessage>) => messages.map(({ content }) => content)
  const memory = new Memory({ path: 'memory.db', extractor, embedder })
  const messages = [{ role: 'user', content: 'x' }]
  const added: SearchResult = await memory.add(messages, { userId: 'noor', metadata: { category: 'a' } })
  await memory.search('x', { filters: { user_id: 'noor', priority: { gte: 5 } }, topK: 3 })
  await memory.update(added.results[0]!.id, 'y')
  const store: Store = await memory.store()
  await store.stats()
  return memory.get(added.results[0]!.id)
}

export function why(error: unknown): string | undefined {
  if (error instanceof UnsupportedError) return error.code
  return error instanceof MemoryToolError ? error.message : undefined
}

/** The shape `betaMemoryTool` of the Anthropic SDK takes. */
type Handlers = {
  view(command: { command: 'view'; path: string; view_range?: Array<number> | null }): Promise<string>
  create(command: { command: 'create'; path: string; file_text: string }): Promise<string>
  str_replace(command: { command: 'str_replace'; path: string; old_str: string; new_str: string }): Promise<string>
  insert(command: { command: 'insert'; path: string; insert_line: number; insert_text: string }): Promise<string>
  delete(command: { command: 'delete'; path: string }): Promise<string>
  rename(command: { command: 'rename'; old_path: string; new_path: string }): Promise<string>
}

export function handlers(store: Store): Handlers {
  return new MemoryFiles(store, 'noor')
}

export const execute = (files: MemoryFiles) => files.execute({ command: 'view', path: '/memories' })

export const byPath = new Memory('memory.db', { options: {} })

// @ts-expect-error A setting of mem0.
export const wrongSetting = new Memory({ llm: { provider: 'openai' } })
