/** The file commands of Anthropic's memory tool, `memory_20250818`, on top of a memoryd store. */

import type { Store } from '../index.js'

/** The `input` of a `tool_use` block of the memory tool. */
export type MemoryCommand =
  | ({ command: 'view' } & ViewCommand)
  | ({ command: 'create' } & CreateCommand)
  | ({ command: 'str_replace' } & StrReplaceCommand)
  | ({ command: 'insert' } & InsertCommand)
  | ({ command: 'delete' } & DeleteCommand)
  | ({ command: 'rename' } & RenameCommand)

export interface ViewCommand {
  path: string
  /** The first and the last line, or -1 for the end of the file. */
  view_range?: Array<number> | null
}

export interface CreateCommand {
  path: string
  file_text: string
}

export interface StrReplaceCommand {
  path: string
  old_str: string
  /** Nothing if it is left out. */
  new_str?: string
}

export interface InsertCommand {
  path: string
  /** The line to insert after, 0 for the beginning. */
  insert_line: number
  insert_text: string
}

export interface DeleteCommand {
  path: string
}

export interface RenameCommand {
  old_path: string
  new_path: string
}

/**
 * The directory `/memories` as documents of a store, which the caller closes.
 *
 * Every file is a document in `collection`, with its path as the title, so a search of the store finds it. Use one
 * collection for each user: a model sees only the files of its own. There are no empty directories; a directory exists
 * as long as there is a file in it.
 *
 * With the Anthropic SDK pass it to `betaMemoryTool(files)`, with the Vercel AI SDK to
 * `anthropic.tools.memory_20250818({ execute: files.execute })`.
 *
 * The commands and the texts they return are those Anthropic documents. They run one after the other. What the model
 * has to correct rejects with a {@link MemoryToolError}.
 */
export declare class MemoryFiles {
  /** `collection` is `memories` by default. */
  constructor(store: Store, collection?: string)

  /** Carries out a command and returns the content of the `tool_result`. Can be passed on without its object. */
  execute(command: MemoryCommand): Promise<string>

  /** Shows a file with line numbers, or what is in a directory, two levels deep. */
  view(command: ViewCommand): Promise<string>

  /** Creates a file. Refuses to overwrite one. */
  create(command: CreateCommand): Promise<string>

  /** Replaces a text that occurs exactly once. */
  str_replace(command: StrReplaceCommand): Promise<string>

  /** Inserts text after a line. */
  insert(command: InsertCommand): Promise<string>

  /** Deletes a file, or a directory with everything in it. The text is removed from the store. */
  delete(command: DeleteCommand): Promise<string>

  /** Moves a file or a directory. Refuses to overwrite anything. */
  rename(command: RenameCommand): Promise<string>

  /** Deletes all files. */
  clear(): Promise<void>
}

/** A command could not be carried out. The message is for the model: return it with `is_error` set. */
export declare class MemoryToolError extends Error {}
