# Memory APIs in use, and what follows for memoryd

Which interfaces developers of agents know, how far memoryd can offer them, and what its own API and its MCP server
could take from them. [migrating.md](migrating.md) is the guide for users. This page has the evidence and the decisions,
for whoever works on memoryd.

Everything was read on 2026-12-24 from the published packages and the documentation of each project, not from
descriptions by others.

## What is used

Stars are those of GitHub. Downloads are of the last month, from the public statistics of [PyPI](https://pypistats.org)
and [npm](https://api.npmjs.org/downloads/point/last-month/mem0ai). They count installs by build servers too, and a
package such as `langchain-core` is installed as a dependency of others, so they show an order of magnitude and not a
number of users. GitHub does not offer the number of dependents in its API, so it is left out.

| System | Stars | PyPI | Version | npm | Version |
|---|---:|---:|---|---:|---|
| [mem0](https://github.com/mem0ai/mem0) | 70,921 | 2,351,239 | `mem0ai` 2.2.1 | 888,711 | `mem0ai` 3.3.1 |
| [Graphiti](https://github.com/getzep/graphiti) | 33,877 | 1,083,718 | `graphiti-core` 1.0.1 | | |
| [Zep Cloud](https://github.com/getzep/zep) | 5,055 | 307,995 | `zep-cloud` 4.2.0 | 704,359 | `@getzep/zep-cloud` 4.2.0 |
| [Letta](https://github.com/letta-ai/letta) | 25,816 | 105,040 | `letta-client` 1.12.1 | 395,688 | `@letta-ai/letta-client` 1.12.1 |
| [LangGraph](https://github.com/langchain-ai/langgraph) | 46,732 | 61,392,122 | `langgraph-checkpoint` 4.4.2 | 23,831,742 | `@langchain/langgraph-checkpoint` 1.2.3 |
| [LangMem](https://github.com/langchain-ai/langmem) | 1,830 | 946,467 | `langmem` 0.0.30 | | |
| [LangChain](https://github.com/langchain-ai/langchain) | 151,139 | 161,268,691 | `langchain-core` 1.9.6 | 38,964,094 | `@langchain/core` 1.5.7 |
| [LlamaIndex](https://github.com/run-llama/llama_index) | 53,377 | 5,249,838 | `llama-index-core` 0.14.26 | 764,015 | `llamaindex` 0.12.1 |
| [OpenAI Agents SDK](https://github.com/openai/openai-agents-python) | 31,525 | 18,855,389 | `openai-agents` 0.30.0 | 9,610,146 | `@openai/agents` 0.25.0 |
| [Anthropic SDK](https://github.com/anthropics/anthropic-sdk-python), whole | 4,218 | 224,959,057 | `anthropic` 2.25.0 | 349,059,269 | `@anthropic-ai/sdk` 1.25.0 |
| [MCP reference servers](https://github.com/modelcontextprotocol/servers), whole | 93,141 | | | 921,842 | `@modelcontextprotocol/server-memory` 2.2.4 |
| [Vercel AI SDK](https://github.com/vercel/ai), whole | 28,720 | | | 212,916,896 | `ai` 7.1.20 |

## The interfaces

### mem0

[Python source](https://github.com/mem0ai/mem0/blob/v2.2.1/mem0/memory/main.py), [Node.js
source](https://github.com/mem0ai/mem0/blob/ts-v3.3.1/mem0-ts/src/oss/src/memory/index.ts),
[quickstart](https://docs.mem0.ai/open-source/python-quickstart), [changes between major
versions](https://docs.mem0.ai/migration/oss-v2-to-v3).

Open-source `Memory` in Python; `AsyncMemory` has the same methods as coroutines, except `close`:

```python
add(messages, *, user_id, agent_id, run_id, metadata, timestamp, expiration_date, infer=True, memory_type, prompt)
search(query, *, top_k=20, filters, threshold=0.1, rerank=False, explain=False, reference_date, show_expired=False)
get(memory_id)
get_all(*, filters, top_k=20, show_expired=False)
update(memory_id, text, metadata, expiration_date, data)  # data is deprecated
delete(memory_id)
delete_all(user_id, agent_id, run_id)
history(memory_id)
reset()
close()
```

| Call | Returns in Python |
|---|---|
| `add` | `{"results": [{"id", "memory", "event": "ADD"}]}`, with `infer=False` also `actor_id` and `role` |
| `search` | `{"results": [{"id", "memory", "hash", "metadata", "score", "created_at", "updated_at"}]}` and those of `user_id`, `agent_id`, `run_id`, `actor_id`, `role`, `attributed_to`, `expiration_date` that were stored; `metadata` is `None` if empty |
| `get` | such an item with `score: None`, or `None` |
| `get_all` | like `search`, without `score` |
| `update`, `delete`, `delete_all` | `{"message": "..."}` |
| `history` | `[{"id", "memory_id", "old_memory", "new_memory", "event", "created_at", "updated_at", "is_deleted", "actor_id", "role"}]` |

Node.js (`mem0ai/oss`) has the methods `add`, `search`, `get`, `getAll`, `update`, `delete`, `deleteAll`, `history` and
`reset` with an options object: `userId`, `agentId`, `runId`, `topK`, `showExpired`, but `user_id`, `agent_id` and
`run_id` inside `filters` and in results. Items have `createdAt` and `updatedAt`, `add` returns `{ id, memory, metadata:
{ event } }`, and the rows of `history` have `previous_value`, `new_value` and `action`, newest first.

What the major versions changed (Python 1.x to 2.x, Node.js 2.x to 3.x): the ids of `search` and `get_all` moved from
arguments into `filters`; `limit` became `top_k` and `topK`, with a default of 20 instead of 100; the threshold is 0.1
where Python had none; `rerank` is off; `data` of `update` became `text`; `add` only reports `ADD`; the graph store was
removed from the open-source package.

The hosted `MemoryClient` is another interface: `add(messages, options)` and `search(query, options)` send a request,
the ids of `add` belong into `filters` in the typed options, and there are methods for exports, webhooks, profiles and
batches. It talks to a service, so there is nothing to replace in a local library.

**memoryd can honour** all of the open-source interface except what needs a model: `infer=True`, `prompt`, procedural
memories and the search by meaning. These are errors, or work with an extractor and an embedder of the caller.

### Zep and Graphiti

[Graphiti source](https://github.com/getzep/graphiti/blob/v1.0.1/graphiti_core/graphiti.py), [Zep
source](https://github.com/getzep/zep-python/blob/v4.2.0/src/zep_cloud/thread/client.py), [Zep on
messages](https://help.getzep.com/adding-messages), [on search](https://help.getzep.com/searching-the-graph).

- Graphiti: `add_episode(name, episode_body, source_description, reference_time, source, ..., *, group_id)`,
  `add_episode_bulk`, `add_triplet`, `search(query, *, group_ids, scope, search_methods, reranker, limit=10,
  search_filters, center_node_uuid, ...)`, `retrieve_episodes`, `remove_episode(episode_uuid, group_id)`. In 1.0 there
  is one `search`, which returns `SearchResults` with `edges`, `nodes`, `episodes` and `communities` and their scores.
  An `EntityEdge` has `fact`, `episodes`, `valid_at`, `invalid_at` and `expired_at`.
- Zep Cloud 4: `thread.create`, `thread.add_messages(thread_uuid, messages, return_context, ...)`, `thread.get_context`,
  `thread.list_messages`; `user.create`, `user.get_node`; `graph.search_edges`, `search_nodes`, `search_episodes`,
  `search_observations` and `graph.query`.

**memoryd can honour** the storage of messages, stated triples, validity over time and the deletion of an episode with
its facts. It cannot honour the point of these systems: a model that turns an episode into entities and facts, and
context written by one. An adapter with these names would return nothing where a graph is expected. There is none; the
guide has a table of counterparts.

### Letta

[Client source](https://github.com/letta-ai/letta-python/blob/v1.12.1/src/letta_client/resources/agents/passages.py),
[memory blocks](https://docs.letta.com/guides/agents/memory-blocks), [archival
memory](https://docs.letta.com/guides/agents/archival-memory).

`blocks.create(label, value, description, limit, read_only, ...)`, `agents.blocks.retrieve`, `update`, `attach` and
`detach`; `agents.passages.create(agent_id, text, tags, created_at)`, `list`, `delete(memory_id, agent_id)` and
`search(agent_id, query, tags, top_k, start_datetime, end_datetime)`; archives shared between agents.

**memoryd can honour** passages as documents. Blocks are text that the runtime of Letta keeps in the prompt, and memoryd
has no runtime. No adapter: the client talks to a server, and code that uses it uses the agents too.

### LangGraph and LangMem

[Source of
`BaseStore`](https://github.com/langchain-ai/langgraph/blob/checkpoint==4.4.2/libs/checkpoint/langgraph/store/base/__init__.py),
[documentation](https://docs.langchain.com/oss/python/langgraph/stores), [tools of
LangMem](https://github.com/langchain-ai/langmem/blob/main/src/langmem/knowledge/tools.py).

- Two abstract methods, `batch(ops)` and `abatch(ops)`, with `GetOp(namespace, key, refresh_ttl)`, `PutOp(namespace,
  key, value, index, ttl)`, `SearchOp(namespace_prefix, filter, limit=10, offset=0, query, refresh_ttl)` and
  `ListNamespacesOp(match_conditions, max_depth, limit=100, offset=0)`. The base class builds `get`, `put`, `search`,
  `delete`, `list_namespaces` and the forms with `a` from them.
- `Item(value, key, namespace, created_at, updated_at)`; `SearchItem` adds `score`.
- `IndexConfig` has `dims`, `embed` and `fields`. The filter knows `$eq`, `$ne`, `$gt`, `$gte`, `$lt` and `$lte`.
- LangMem has no storage of its own: `create_manage_memory_tool` and `create_search_memory_tool` use a `BaseStore`, and
  its memory managers do too, with a model.

**memoryd can honour** all of it except vectors and expiry. Expiry is optional in the interface.

### LangChain

[Retriever](https://github.com/langchain-ai/langchain/blob/langchain-core==1.9.6/libs/core/langchain_core/retrievers.py),
[chat
history](https://github.com/langchain-ai/langchain/blob/langchain-core==1.9.6/libs/core/langchain_core/chat_history.py).

`BaseRetriever` asks for `_get_relevant_documents(query, *, run_manager) -> list[Document]`. `BaseChatMessageHistory`
asks for `messages`, `add_messages` and `clear`. It is deprecated since `langchain-core` 1.6.4 and will be removed in
2.0, like `RunnableWithMessageHistory`; the current abstraction is a checkpointer of LangGraph within a thread and a
`BaseStore` across threads.

**memoryd can honour** both. The history is there for code that has it.

### LlamaIndex

[Retriever](https://github.com/run-llama/llama_index/blob/v0.14.26/llama-index-core/llama_index/core/base/base_retriever.py),
[memory](https://github.com/run-llama/llama_index/blob/v0.14.26/llama-index-core/llama_index/core/memory/memory.py).

`BaseRetriever` asks for `_retrieve(query_bundle) -> list[NodeWithScore]` and optionally `_aretrieve`. `Memory` manages
the context window: a queue of messages limited by tokens, and blocks that get what falls out of it, some written by a
model.

**memoryd can honour** the retriever. The queue is not its task.

### OpenAI Agents SDK

[Python source](https://github.com/openai/openai-agents-python/blob/v0.30.0/src/agents/memory/session.py), [Node.js
source](https://github.com/openai/openai-agents-js/blob/v0.25.0/packages/agents-core/src/memory/session.ts),
[documentation](https://openai.github.io/openai-agents-python/sessions/).

`Session` is a protocol: `session_id`, `session_settings`, and the coroutines `get_items(limit)`, `add_items(items)`,
`pop_item()` and `clear_session()`. In Node.js `getSessionId`, `getItems`, `addItems`, `popItem` and `clearSession`, and
optional methods. Items are those of the Responses API, with tool calls and reasoning, and have to come back unchanged.
For long-term memory the SDK has only the capability `Memory` of its sandbox agents, which writes files into the
workspace with a model; no other storage can be plugged in there.

**memoryd can honour** the protocol: an item is a turn, with the whole item as its metadata. Only Python has an adapter
so far.

### Anthropic's memory tool

[Documentation](https://platform.claude.com/docs/en/agents-and-tools/tool-use/memory-tool), [Python
helper](https://github.com/anthropics/anthropic-sdk-python/blob/v2.25.0/src/anthropic/lib/tools/_beta_builtin_memory_tool.py),
[TypeScript helper](https://github.com/anthropics/anthropic-sdk-typescript/blob/main/src/helpers/beta/memory.ts).

The tool `{"type": "memory_20250818", "name": "memory"}` runs in the application. The model sends one of these:

| `command` | Other fields |
|---|---|
| `view` | `path`, optional `view_range` |
| `create` | `path`, `file_text` |
| `str_replace` | `path`, `old_str`, optional `new_str` |
| `insert` | `path`, `insert_line`, `insert_text` |
| `delete` | `path` |
| `rename` | `old_path`, `new_path` |

All paths are under `/memories`, which itself can be neither deleted nor renamed. The answers are texts, and the
documentation has their wording.

**memoryd can honour** all of it for text files.

### Vercel AI SDK

[Documentation](https://ai-sdk.dev/docs/agents/memory). It has no interface for memory or retrieval. It names three
ways: tools defined by a provider, for which it shows Anthropic's memory tool with an `execute` function; providers with
memory of their own; and tools you write. The handler for the memory tool covers the first.

### The MCP reference memory server

[Source](https://github.com/modelcontextprotocol/servers/blob/main/src/memory/index.ts), version 2.2.4 on npm. Nine
tools over a graph of entities, each with a list of observations, and relations. [Below](#a-profile-for-the-mcp-server)
is what memoryd would need to answer to them.

## What memoryd offers

| Layer | Python | Node.js | Mapping |
|---|---|---|---|
| mem0 | `memoryd.compat.mem0` | `memoryd/compat/mem0` | A memory is a document with a random id. A scope is a collection. |
| LangGraph | `memoryd.integrations.langgraph` | | An item is a document with the value as metadata. A namespace is a collection. |
| Retrievers | `memoryd.integrations.langchain`, `.llama_index` | | A hit becomes a document or a node, its reference the id. |
| Histories | `memoryd.integrations.langchain`, `.openai_agents` | | A session is a conversation. A message is a turn with the whole message as metadata. |
| Memory tool | `memoryd.integrations.memory_tool`, `.anthropic` | `memoryd/integrations/memory-tool` | A file is a document. |

The layers map names and errors and contain no ranking. Decisions with alternatives:

- **All scopes in one store, not a store for each.** `design.md` says that isolation is by file. mem0 asks for
  everything of a user across agents and runs, `get(memory_id)` names no scope, and LangGraph searches by prefix; with a
  file for each scope every such call would have to open and merge many. A search is always limited to the collections
  of the scope, and tests check that nothing crosses. What crosses are word frequencies: how rare a word is depends on
  all users. Who needs more than that opens a store for each tenant, which every constructor allows.
- **A scope is a path of collections.** The ids of mem0 are levels, the user first: `mem0/items/user_id=noor/run_id=r1`.
  A namespace of LangGraph is one as well. Everything of a user or below a namespace is then a filter by prefix. When
  only an agent or a run is named, the list of collections says which have it. Ids are percent-encoded, so none can
  contain a level of another. They are not looked up in the metadata, because a redaction hook could have changed them
  there.
- **What a filter can check, the store checks.** Conditions of mem0 that compare a text for equality become
  `Filter.metadata`, and mem0's fields are kept flat in the metadata for that. Everything else is checked for each hit,
  and a search that comes back with too little is repeated with the highest limit.
- **The id of a memory is that of its document**, not a reference such as `doc:<id>#0`. An update changes the number of
  a reference, and a long memory has several.
- **`score` is `scores.evidence`, not `scores.fused`.** mem0 and LangGraph users compare scores with a threshold from 0
  to 1. Only the evidence is such a number. With an embedder the score is the similarity if that is higher, and the
  threshold is the limit for both, so an item is found exactly if its score reaches it. The order still follows `fused`.
- **`threshold` is not `min_confidence`.** mem0 compares its `threshold` with the `score` it returns, so the layer does
  the same. The confidence is another number on another scale: in the benchmarks a limit of 0.05 already lost 14 to 35%
  of the evidence, and 0.1 is the default of mem0. The search of LangGraph has no threshold. The retrievers take any
  query through `to_query`.
- **mem0 without an embedder falls back to the latest memories.** Its quickstart asks "What do you know about me?", and
  code written for it takes some answer for granted. An empty one would be right for memoryd and useless there. The
  alternatives were an error, which breaks the quickstart, and a made-up score, which would hide that nothing matched.
  The score of these results is 0, and a threshold above the default asks for matches only.
- **Refuse instead of ignore.** A setting or argument that would change the result in the original and cannot be
  honoured is an `UnsupportedError`. The exception is `rerank`, which mem0 itself ignores without a reranker.
- **`infer` has no default of `True`.** Left out, it means "with the extractor, if there is one". Otherwise the
  quickstart of mem0 would fail on its first call. Given as `True`, it insists.
- **The two packages share their layout**, so an application in Python and one in Node.js can use one store.

Tests run the same calls against the original and the layer, and compare shapes or answers: `mem0ai` with a stubbed
model, `InMemoryStore`, `SQLiteSession` and the file system tools of the Anthropic SDKs. The pinned versions are in the
dependency group `integrations` of `bindings/python/pyproject.toml` and in the first lines of the tests of `bindings/node`.

## What the API of memoryd took from this

The library has since closed most of the gaps the layers had to work around, so they are thin now:

| Gap | What there is now |
|---|---|
| A search needed a `Query`. | `store.search("text")` works in Rust, Python and Node.js. Further settings still go into a `Query`. |
| `meta` was guessed wrong. | It is called `metadata` everywhere, as in all systems above. |
| Collections could only be found by their exact name. | `Filter.collection_prefixes` and `Store::collections`. |
| Metadata could not be filtered. | `Filter.metadata`, for equality of fields on the first level. |
| A turn had no metadata and could not be deleted alone. | `Turn.metadata` and `Store::delete_turn`. |
| A fact could only be deleted with its source or its entity. | `Store::delete_observation` |
| A search returned at most 100 hits, whatever its limit. | The limit goes up to 10,000, and above it is an error. |
| A budget could not be left out. | `Query::no_budget`, `budget=None` in Python and `budget: null` in Node.js. |
| The metadata of a hit took a second call for each source. | `Query::metadata`. The mem0 layers use it. |
| A message could not be found by the id of the application. | `Turn::key` and `Store::turn`. |
| Several stores had to be searched one by one. | `Federation`. |

### Still open

- **`store.search("text", limit=5)` in Python and `store.search('text', { limit: 5 })` in Node.js.** The systems above
  take the settings as named arguments next to the text. Here a query with settings is an object of its own, as in Rust.
- **Conditions other than equality** in `Filter.metadata`. The layers check them for each hit.
- **Frequencies by filter.** With many users in one store, a word that all of them use is common for each of them. Until
  frequencies can be counted within a filter, a store for each tenant is the way to keep them apart. `Federation` searches
  a few of them together.

### Names to keep

| Name | Considered | Why it stays |
|---|---|---|
| `put_document` | An alias `add`. | `add` appends in mem0 and Letta, and can store the same text twice. `put` replaces by key, in LangGraph and here. An alias would promise the other behaviour. |
| `scores.fused`, `scores.evidence` | A field `score` on a hit. | Elsewhere one number both orders results and is compared with a threshold. Here these are two. A `score` with either would be wrong for the other use, and the first bug report would be about the order or about the threshold. |
| `collection` | The arguments `user_id`, `agent_id` and `run_id`. | They are one convention among several: LangGraph has namespaces, Graphiti groups, the memory tool paths. A label serves them all, because collections can be found by prefix. |
| `delete_source`, `delete_entity` | One `delete`. | The ids of the two are independent, so a single method would have to guess. |
| `limit` | `top_k`. | LangGraph, Graphiti and the Agents SDK say `limit`, mem0 and Letta `top_k`. |
| `Turn.text`, `Turn.author` | `content` and `name`, as in chat messages. | A close call. `text` is what documents, hits and passages say as well, and content that is not text cannot be stored. |
| `min_evidence` | `threshold`. | It is one of two limits; the other is `min_similarity`. |

## A profile for the MCP server

A specification for `memoryd mcp --profile memory-server`, so that prompts and agents written for
`@modelcontextprotocol/server-memory` 2.2.4 keep working. It is not implemented. The profile replaces the tools of
memoryd; both sets together would leave the model with two ways to store the same thing.

### Tools

Names, fields and types have to be exactly these. `?` marks an optional field.

```ts
type Entity = { name: string; entityType: string; observations: string[] }
type ReadEntity = Entity & { observationCount?: number } // an integer, only if observationLimit was given
type Relation = { from: string; to: string; relationType: string }
type Graph = { entities: ReadEntity[]; relations: Relation[] }
type Done = { success: boolean; message: string }
```

| Tool | Input | `structuredContent` | JSON in the first text block |
|---|---|---|---|
| `create_entities` | `{ entities: Entity[] }` | `{ entities: Entity[], skipped?: string[] }` | the array `entities` |
| `create_relations` | `{ relations: Relation[] }` | `{ relations: Relation[], skipped?: Relation[] }` | the array `relations` |
| `add_observations` | `{ observations: { entityName: string, contents: string[] }[] }` | `{ results: { entityName: string, addedObservations: string[] }[] }` | the array `results` |
| `delete_entities` | `{ entityNames: string[] }` | `Done` | `message`, as plain text |
| `delete_observations` | `{ deletions: { entityName: string, observations: string[] }[] }` | `Done` | `message`, as plain text |
| `delete_relations` | `{ relations: Relation[] }` | `Done` | `message`, as plain text |
| `read_graph` | `{ entityTypes?: string[], observationLimit?: number }` | `Graph` | the same object |
| `search_nodes` | `{ query: string, limit?: number, observationLimit?: number }` | `Graph` | the same object |
| `open_nodes` | `{ names: string[], observationLimit?: number }` | `Graph` | the same object |

- `entityTypes` has at least one element, `query` at most 2048 characters, `limit` is an integer of at least 1 and
  `observationLimit` one of at least 0. JSON is indented by two spaces.
- Annotations: `openWorldHint` is false for all, `idempotentHint` true for all. `readOnlyHint` is true for the three
  that read, `destructiveHint` for the three that delete.
- The resource `memory://knowledge-graph` (`knowledge-graph`, `application/json`) has the whole graph as `Graph`.
  Clients can subscribe to it. This can come later: few prompts name it.
- `--read-only` leaves `read_graph`, `search_nodes` and `open_nodes`.

### Behaviour

- **`create_entities`** skips a name that exists or was already in the call, with its observations. `skipped` lists
  these names, only if there are any, and a second text block says so: "Skipped 1 entity that already exists: Mira. Its
  observations were not added; use add_observations for existing entities." Equal observations of one entity are stored
  once.
- **`create_relations`** fails as a whole if an end does not exist: "Entity with name Mira not found". What exists is
  skipped and reported in the same way.
- **`add_observations`** fails as a whole with the same message. `addedObservations` lists only the new ones.
- **`delete_entities`** also deletes the observations of the entity and every relation that touches it. The messages are
  "Entities deleted successfully", or "Deleted 1 of 2 entities. Not found: Bram". `success` is true either way.
- **`delete_observations`** matches the exact text: "Observations deleted successfully", or "Deleted 1 of 3
  observations. Entities not found: Bram".
- **`delete_relations`** matches all three fields: "Relations deleted successfully", or "Deleted 1 of 2 relations. The
  rest matched nothing."
- **`read_graph`** returns everything, or the entities of the given types and the relations that touch one of them.
- **`search_nodes`** returns entities whose name, type or an observation contains the query, without regard to case, and
  every relation that touches one of them. **`open_nodes`** does the same for exact names and skips unknown ones.
- **`observationLimit`** keeps the first observations in the order they were added and adds `observationCount`.
- A failure is a result with `isError` and the message as text.

### Mapping

The profile can be built on the library as it is:

| Reference server | memoryd |
|---|---|
| Entity | `Entity` with the name as `id` and `name`, and `entityType` as `kind`. The empty type is no `kind`. |
| Observation | A document with the text, the entity as title, and `{ entity, position }` as metadata, in the collection `memory-server/observations`. Its id is a hash of name and text, so the same text is not stored twice. |
| Relation | A document with the text `<from> <relationType> <to>` and the three fields as metadata, in the collection `memory-server/relations`, and an `Observation` of the graph between the two entities with this document as its source. |
| Deleting an observation or a relation | `delete_source`, which takes the fact with it. |
| Deleting an entity | `delete_source` for its documents and relations, then `delete_entity`. |

Where memoryd differs, and what to do about it:

- **Search.** The substring rule is the contract: somebody searches for `quill` and expects `Quillhaven`. The reference
  server also reads its whole file for each search, so a scan of the two collections is no step back. Append what the
  search of memoryd finds beyond it, up to `limit`. Then a question in several words, which contains no literal match,
  finds something as well. Results in addition do not break a prompt; missing ones do.
- **Relations are not declared.** They are events with the default half-life, and the profile returns all of them,
  whatever their weight.
- **All or nothing.** Check first, then store all documents with `put_documents`, which is one transaction. The facts of
  relations are a second one. Store them last: a relation without its fact is still returned, because the profile reads
  the documents.
- **Redaction** applies. Report the text as it was stored, so that a later `delete_observations` with that text matches.
- **The label that stored text is data** does not fit into these schemas. Put it into the `instructions` of the server
  and into a second text block of the three tools that read.
- **Entities stored in another way**, by the native tools or a binding, appear without observations. That is an
  advantage: the same store can serve both profiles, one after the other or in two servers.
- **Existing files.** `memory.jsonl` has a line for each `{"type": "entity", "name", "entityType", "observations"}` and
  `{"type": "relation", "from", "to", "relationType"}`. A command that imports it is worth more to somebody who changes
  than the profile alone.
- **Settings.** `MEMORY_FILE_PATH` is not read, because a store is another format. The limits `MEMORY_MAX_ENTITIES`,
  `MEMORY_MAX_RELATIONS` and `MEMORY_MAX_FILE_BYTES` are unset by default and can be left out.
