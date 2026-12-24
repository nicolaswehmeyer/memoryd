/**
 * The interface of the open-source `Memory` of mem0 3.x: `import { Memory } from 'memoryd/compat/mem0'` replaces
 * `import { Memory } from 'mem0ai/oss'`. No model is called unless the caller passes one: messages are stored word for
 * word apart from redacted secrets, one memory for each, and a search matches words. An `extractor` makes something
 * else of the messages, and an `embedder` adds the search by meaning.
 */

import type { Embedder, Options, Store } from '../index.js'

/** A message of a chat. Only text can be stored. */
export interface Message {
  role: string
  content: string | { type: 'text'; text: string } | Array<{ type: 'text'; text: string }>
}

/** A message as an extractor gets it. */
export interface TextMessage {
  role: string
  content: string
}

export interface MemoryConfig {
  /** The file, by default the environment variable `MEMORYD_STORE` or `memory.db` in the current folder. */
  path?: string
  /** Gets the messages of one `add` without those of the role `system`, and returns the memories to store. */
  extractor?: (messages: Array<TextMessage>) => Array<string> | Promise<Array<string>>
  /** Gives every memory a vector, so that a search also finds what shares no word with the query. */
  embedder?: Embedder
  /** The options of the store. */
  options?: Options
}

export interface MemoryItem {
  id: string
  memory: string
  hash?: string
  createdAt?: string
  /** Missing for a message that was stored as it is and has not changed since. */
  updatedAt?: string
  /**
   * The share of the query's words this memory has, from 0 to 1, where rare words weigh more, or the cosine similarity if
   * there is an embedder and that is higher. 0 for a memory that was only returned because nothing was found. Only in a
   * search.
   */
  score?: number
  metadata?: Record<string, any>
  user_id?: string
  agent_id?: string
  run_id?: string
  /** The scores of memoryd, with `explain`. */
  score_details?: { fused: number; evidence?: number; similarity?: number; confidence?: number }
}

export interface SearchResult {
  results: Array<MemoryItem>
}

/**
 * At least one of the three ids, and conditions for the metadata: a value, an array of values, `'*'` for any, an object
 * with the operators `eq`, `ne`, `gt`, `gte`, `lt`, `lte`, `in`, `nin`, `contains` and `icontains`, or arrays of such
 * filters under `AND`, `OR` and `NOT`.
 */
export interface SearchFilters {
  user_id?: string
  agent_id?: string
  run_id?: string
  [key: string]: any
}

export interface Entity {
  userId?: string
  agentId?: string
  runId?: string
}

export interface AddMemoryOptions extends Entity {
  metadata?: Record<string, any>
  /** Can hold the ids instead. */
  filters?: SearchFilters
  /** `false` stores the messages as they are, also with an extractor. `true` insists on one. */
  infer?: boolean
  /** A date (YYYY-MM-DD) after which the memory is hidden. */
  expirationDate?: string | null
}

export interface UpdateMemoryOptions {
  text?: string
  /** @deprecated Use `text`. */
  data?: string
  /** Added to the metadata there is. */
  metadata?: Record<string, any>
  /** A date (YYYY-MM-DD), or `null` to remove it. */
  expirationDate?: string | null
}

export interface GetAllMemoryOptions {
  /** 20 by default. */
  topK?: number
  filters?: SearchFilters
  showExpired?: boolean
}

export interface SearchMemoryOptions extends GetAllMemoryOptions {
  /** The lowest score that counts, 0.1 by default. */
  threshold?: number
  /** Adds the scores of memoryd as `score_details`. */
  explain?: boolean
  /** Changes nothing, as in mem0 without a reranker. */
  rerank?: boolean
}

export type DeleteAllMemoryOptions = Entity

/** A version of a memory. */
export interface HistoryRow {
  id: number
  memory_id: string
  previous_value: string | null
  new_value: string
  action: 'ADD' | 'UPDATE'
  created_at: string
  updated_at: string | null
  is_deleted: 0
}

/** The memories of any number of users, agents and runs in one store. */
export declare class Memory {
  /** The store is opened in the background. The first call reports it when that fails. */
  constructor(config?: MemoryConfig)
  /** With the path in front, as in Python. */
  constructor(path: string, settings?: Omit<MemoryConfig, 'path'>)

  /** The same as the constructor. Throws an {@link UnsupportedError} for the settings of mem0. */
  static fromConfig(config: MemoryConfig): Memory

  /** The store behind this memory, for everything mem0 has no method for. */
  store(): Promise<Store>

  /**
   * Stores messages under at least one of the three ids. With an extractor its texts become the memories, and the
   * messages are kept as a conversation of the store. Without one every message becomes a memory as it is. Messages of
   * the role `system` are left out.
   */
  add(messages: string | Array<Message>, config: AddMemoryOptions): Promise<SearchResult>

  /**
   * Searches the memories that pass the filters. The best come first; the order also depends on other things than the
   * score.
   *
   * Without an embedder a question can share no word with any memory. Then the memories changed most recently are
   * returned with the score 0, unless `threshold` is raised above its default.
   */
  search(query: string, config: SearchMemoryOptions): Promise<SearchResult>

  /** One memory, or `null` if there is none with this id. */
  get(memoryId: string): Promise<MemoryItem | null>

  /** The memories that pass the filters, most recently changed first. */
  getAll(config: GetAllMemoryOptions): Promise<SearchResult>

  /** Replaces the text of a memory, adds to its metadata, or changes its expiration date. */
  update(memoryId: string, config: string | UpdateMemoryOptions): Promise<{ message: string }>

  /** Deletes a memory with its history. Its text is removed from the file. */
  delete(memoryId: string): Promise<{ message: string }>

  /** Deletes every memory that has all the given ids, and the messages an extractor got for them. */
  deleteAll(config: DeleteAllMemoryOptions): Promise<{ message: string }>

  /** Every version of a memory, newest first. Empty once the memory is deleted. */
  history(memoryId: string): Promise<Array<HistoryRow>>

  /** Deletes everything this interface has stored. Whatever else is in the store stays. */
  reset(): Promise<void>

  /** Closes the store. */
  close(): Promise<void>
}

/** mem0 can do this, and memoryd cannot. Thrown before anything is written, instead of ignoring the option. */
export declare class UnsupportedError extends Error {
  code: 'UNSUPPORTED'
}
