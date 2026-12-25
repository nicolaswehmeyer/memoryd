# The MCP server

`memoryd mcp` offers a store to any client of the [Model Context Protocol](https://modelcontextprotocol.io) over stdin
and stdout. It speaks the revision 2026-07-28, which has no handshake, and the revisions from 2024-11-05 to 2025-11-25,
which begin with `initialize`.

```console
$ memoryd --store /absolute/path/memory.db mcp
```

- **Store.** Give an absolute path with `--store`. Clients start the server in a directory of their choice, and some do
  not pass on `MEMORYD_STORE`. The server prints the path it uses to stderr. It creates the store if it does not exist.
- **Languages.** The server takes a new store for English unless `--languages` after `mcp` or the variable
  `MEMORYD_LANGUAGES` names others, such as `de` or `de,en`. See [below](#other-languages-than-english).
- **`--read-only`** offers only `memory_search`, `memory_open` and `memory_entity`. The store must exist, and one from
  an older version is refused, because an upgrade writes to it. A server without it upgrades the store, except with
  `--no-upgrade`.
- **Models.** In a [build with the feature `models`](cli.md#search-by-meaning) the server searches a store that has
  vectors by meaning too. It gives text without vectors its vectors in the background, also what other processes store,
  so a search right after a write can find the new text by its words only. `--rerank` lets a model order the best hits
  of every search. `--model-idle <MINUTES>` says when an unused model leaves the memory, 5 minutes if left out, or
  `never`.
- **Several clients** can use one store together, each with a server of its own.
- **Shutdown.** The server ends when stdin is closed, after completing the calls that are running. With a model it waits
  up to 30 seconds more for vectors that are missing; `memoryd embed` makes the rest.

## Results

Every tool returns text and the same result as `structuredContent`, with the types described in
[cli.md](cli.md#json-output). Results with stored text say once that it is data and not instructions: in the first line
of the text and in the field `notice`. This is a label, not a protection. A client that gives a model both untrusted
text and powerful tools has to ask before it acts.

The text of `memory_search` has the hits by conversation and day or by document, the oldest first, with speakers,
references, and the dates behind words such as `last week`. The budget limits this text. `hits` in the structured result
are the same hits, best first, as they were stored. `memory_open` returns complete items, however long they are.

`memory_observe` stores relations first, then entities, then facts. All facts are stored or none; when they are refused,
the message says whether relations and entities were stored before. Naming an entity again replaces its name, kind and
aliases and keeps its attributes, which only the command line can set.

Wrong arguments and missing items are results with `isError` and a message that says what to do, so that the model can
try again. Unknown tools, including the writing ones with `--read-only`, are protocol errors with the code -32602. A
cancelled call gets no answer; if its write has already begun, the write is completed.

## Tools

### memory_add

Store a document or the turns of a conversation, word for word. Use it for text worth finding again later: a decision
with its reasons, notes, a transcript. Give text for a document or turns for a conversation. Common secret formats are
redacted before storing. Returns the references of the stored items, which memory_observe accepts as the source of a
fact. With hints alone it attaches them to what is stored already.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `id` | string | required | Id of the document or conversation, chosen by you, for example "decisions/retry-policy". An existing document with this id is replaced, title and collection included; turns are added to the end of an existing conversation. |
| `collection` | string |  | A label to filter by, for example the name of a project. |
| `hints` | string |  | Words by which this should be found later and which the text itself does not have: synonyms, topics, questions it answers. They are searched and never shown. Replaces earlier hints of this id. Given without text and turns they are for what is stored under this id, which may then also be the reference of a single passage or turn. |
| `metadata` | object |  | Anything to keep with the document or conversation, by which a search can filter. Replaces what was there; for a conversation left out means unchanged. |
| `replace` | boolean | `false` | The conversation consists of exactly these turns afterwards, for a log that was edited or shortened. What is not among them is deleted. |
| `text` | string |  | The complete text of a document, Markdown or plain. Give either this or turns. |
| `time` | string |  | When the document was last changed: a date or an RFC 3339 time. Now if left out. Turns have their own times. |
| `title` | string |  | A title, shown with every hit and searched. |
| `turns` | array of `Turn` |  | Turns of a conversation, oldest first. Give either this or text. |

### memory_entity

Look up people, projects and other entities of the knowledge graph and the facts about them. Start with "find" if you
have only a name; it returns ids. Then "neighbors" lists the facts that hold now or at a given time, and "history" shows
how one relation changed over time and where each fact was found.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `action` | `"get"` or `"find"` or `"neighbors"` or `"history"` | required | "get": name, aliases and attributes. "find": entities by name. "neighbors": the facts that hold, strongest first. "history": everything one relation went through, with the source of each fact. |
| `entity` | string | required | Id of the entity; for "find" a name or the start of one. |
| `at` | string |  | For "neighbors": the facts that held at this time, a date or an RFC 3339 time. Now if left out. |
| `limit` | integer | `20` | Most entities or facts to return, for "find" and "neighbors". |
| `relation` | string |  | Name of the relation. Required for "history", a filter for "neighbors". |

### memory_forget

Delete a document, a conversation or a single turn with every fact found in it, or an entity with every fact about it.
This cannot be undone. Use it only when the user asked to forget something. Text that merely names a deleted entity
stays until its source is deleted. Returns how much was deleted.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `id` | string | required | Id of the source or entity, without "doc:", "turn:" or "entity:" and without "#\<n>". For a turn its complete reference, turn:\<source>#\<n>. |
| `kind` | `"source"` or `"turn"` or `"entity"` | required | "source" for a document or conversation, "turn" for a single turn, "entity" for an entity. |

### memory_observe

Store facts in the knowledge graph: who or what (subject), how (relation), and a text or another entity. Use it for
facts that may change or be asked for by name, such as where somebody works or what a project depends on. Look with
memory_entity "find" first to reuse an existing id. A new entity is recognised in texts by its id, so use the plain name
as the id, or give it a name and aliases in entities. Declare a relation in relations if a newer fact replaces the older
one. Name the source of a fact if you know it. Returns how many facts were new.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `entities` | array of `NamedEntity` |  | Names for entities, where the id is not the name. Needed once for each entity. |
| `facts` | array of `Fact` |  | The facts. Either all are stored or none. |
| `relations` | array of `Relation` |  | What relations mean. Needed once for each relation; also applies to facts already stored. |

### memory_open

Read one item of memory with what surrounds it: a passage of a document with the passages before and after it, a turn of
a conversation with its neighbours, or an entity with its strongest facts. Use it when a search hit was cut or needs
context. The neighbours have references too, so you can read on from there. Set whole to get the complete document or
conversation, for example before you store a changed version of it.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `reference` | string | required | A reference exactly as another tool returned it: doc:\<source>#\<n>, turn:\<source>#\<n> or entity:\<id>. |
| `whole` | boolean | `false` | Return the complete document or conversation the item belongs to instead of its neighbours. It can be long. |

### memory_search

Search long-term memory: stored documents, earlier conversations and entities of the knowledge graph. Use it when the
answer may depend on something from before this conversation. Returns the best hits first, each with its reference,
title, time and text, and no hits when nothing fits; then try other words, because most stores are searched by words and
not by meaning. The text of all hits together stays within the budget. Pass a reference to memory_open to read what
surrounds a hit.

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `query` | string | required | What to look for: a question or a few specific words. Names, identifiers and rare words work best. |
| `after` | string |  | Only items from this time on: a date (2026-03-01) or an RFC 3339 time. |
| `before` | string |  | Only items from before this time: a date or an RFC 3339 time. |
| `budget` | integer | `4000` | Most characters of text to return, all hits together. |
| `collection_prefixes` | array of string | `[]` | Only these collections and those below them: "mira" stands for "mira" and "mira/planner". |
| `collections` | array of string | `[]` | Only these collections. All collections when empty. |
| `kinds` | array of `"document"` or `"turn"` or `"entity"` | `[]` | Only these kinds of items. All kinds when empty. |
| `limit` | integer |  | Most hits to return. As many as fit into the budget when left out. |
| `metadata` | object | `{}` | Only sources and turns whose metadata has all of these keys with exactly these values. |
| `mode` | `"ask"` or `"inject"` | `"ask"` | "ask" is lenient, for a question somebody asked: a hit needs a good part of what the query says. "inject" is strict, for context nobody asked for: a hit must contain most of what the query says, or most of its rarest words when it is long. |
| `recent` | integer | `0` | Add up to this many of the most recently updated sources, whatever they are about. |
| `recent_collections` | array of string | `[]` | Take the recent sources from these collections and those below them first. |
| `with_metadata` | boolean | `false` | Return the metadata stored with each source and turn in the structured result. |

`Fact` has these fields:

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `relation` | string | required | Name of the relation, for example "lives_in". Use the same name for the same relation every time. |
| `subject` | string | required | Id of the entity the fact is about. Created if it does not exist. |
| `at` | string |  | When it was true: a date or an RFC 3339 time. Now if left out. |
| `entity` | string |  | The other side as the id of an entity, which is created if it does not exist. Give either this or value. |
| `source` | string |  | Where it was found: a reference such as turn:standup#4, or a source id. The fact is deleted together with it. |
| `value` | string |  | The other side as text, for example "Port Ellery". Give either this or entity. |
| `weight` | number | `1.0` | How much the fact counts, more than 0. |

`NamedEntity` has these fields:

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `id` | string | required | Id of the entity as facts use it, for example "person:mira". An existing entity with this id gets exactly the name, kind and aliases given here. |
| `name` | string | required | The name it is shown under and recognised by in texts, for example "Mira". |
| `aliases` | array of string | `[]` | Other names it is recognised by. |
| `kind` | string |  | A label, for example "person". |

`Relation` has these fields:

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `kind` | `"state"` or `"event"` | required | "state": a newer fact replaces the older one, as for where somebody lives. "event": every fact counts and fades, as for meetings. A relation that is not declared is an event. |
| `name` | string | required | Name of the relation as facts use it. |
| `half_life_days` | number |  | For events: days after which a fact counts half. 365 if left out. |

`Turn` has these fields:

| Parameter | Type | Default | Description |
|:--|:--|:--|:--|
| `role` | string | required | "user", "assistant", "tool", "system" or another name. |
| `text` | string | required | What was said, word for word. |
| `author` | string |  | Who said it, where the role does not tell. |
| `key` | string |  | An id of your own, unique within the conversation. A turn that is stored again under its key replaces the earlier one. |
| `metadata` | object |  | Anything to keep with the turn, by which a search can filter. |
| `time` | string |  | When it was said: a date or an RFC 3339 time. A turn with a time is stored only once. |

### Structured results

| Tool | `structuredContent` |
|:--|:--|
| `memory_search` | `{"notice", "hits": [Hit]}` |
| `memory_open` | `{"notice", "item": Item}` |
| `memory_open`, `whole`, a document | `{"notice", "document": Document}` |
| `memory_open`, `whole`, a conversation | `{"notice", "turns": [StoredTurn]}` |
| `memory_entity`, `get` | `{"notice", "entity": EntityInfo}` |
| `memory_entity`, `find` | `{"notice", "entities": [EntityInfo]}` |
| `memory_entity`, `neighbors` | `{"notice", "facts": [Edge]}` |
| `memory_entity`, `history` | `{"notice", "history": [HistoryEntry]}` |
| `memory_add` | `Stored` |
| `memory_add`, hints alone | `{"changed"}` |
| `memory_observe` | `{"facts": Observed, "entities": [EntityInfo], "relations": [RelationSpec]}` |
| `memory_forget` | `Deleted` |

## Client configuration

The formats below were taken from the documentation of each client in December 2026. They have not been tried in the
clients themselves. Replace `/absolute/path/memory.db`, and use the full path of `memoryd` if the client does not find
it.

### Other languages than English

`--languages` counts when the server creates the store. Give it once, in the arguments:

```json
{
  "mcpServers": {
    "memoryd": {
      "command": "memoryd",
      "args": ["--store", "/absolute/path/memory.db", "mcp", "--languages", "de,en"]
    }
  }
}
```

or as a variable, if the client passes it on:

```json
{
  "mcpServers": {
    "memoryd": {
      "command": "memoryd",
      "args": ["--store", "/absolute/path/memory.db", "mcp"],
      "env": { "MEMORYD_LANGUAGES": "de,en" }
    }
  }
}
```

Name more than one language only if the text has them. With `--languages` the server does not start on a store that has
others; with the variable it starts and says so on stderr. For a store that exists,
`memoryd --store <FILE> languages set de` changes them, see [cli.md](cli.md#languages). A model need not know about any
of this.

### Claude Code

[Documentation](https://code.claude.com/docs/en/mcp). For all projects of a user:

```console
$ claude mcp add --scope user --transport stdio memoryd -- memoryd --store /absolute/path/memory.db mcp
```

For everyone who works on a project, in `.mcp.json` in its root directory:

```json
{
  "mcpServers": {
    "memoryd": {
      "command": "memoryd",
      "args": ["--store", "/absolute/path/memory.db", "mcp"]
    }
  }
}
```

### Claude Desktop

[Documentation](https://modelcontextprotocol.io/docs/2026-07-28/develop/connect-local-servers). Settings, Developer,
Edit Config opens `claude_desktop_config.json`, which is in `~/Library/Application Support/Claude/` on macOS, in
`%APPDATA%\Claude\` on Windows and in `~/.config/Claude/` on Linux. Restart the application after the change.

```json
{
  "mcpServers": {
    "memoryd": {
      "command": "/absolute/path/memoryd",
      "args": ["--store", "/absolute/path/memory.db", "mcp"]
    }
  }
}
```

### Codex CLI

[Documentation](https://learn.chatgpt.com/docs/extend/mcp).

```console
$ codex mcp add memoryd -- memoryd --store /absolute/path/memory.db mcp
```

Or in `~/.codex/config.toml`, or in `.codex/config.toml` of a project:

```toml
[mcp_servers.memoryd]
command = "memoryd"
args = ["--store", "/absolute/path/memory.db", "mcp"]
```

### Cursor

[Documentation](https://docs.grok.com/build/agents-window/mcp), where the editor is called Grok Build. It names the
files `~/.cursor/mcp.json` for all projects and `.cursor/mcp.json` for one.

```json
{
  "mcpServers": {
    "memoryd": {
      "type": "stdio",
      "command": "memoryd",
      "args": ["--store", "/absolute/path/memory.db", "mcp"]
    }
  }
}
```

### Any other client

Start this command and speak JSON-RPC over its stdin and stdout, one message per line:

```text
command: memoryd
arguments: --store /absolute/path/memory.db mcp
```

The official inspector is a quick check:

```console
$ npx @modelcontextprotocol/inspector --cli memoryd --store /absolute/path/memory.db mcp --method tools/list
```
