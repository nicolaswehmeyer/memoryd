# Coming from another memory system

memoryd offers its store through the interfaces of other libraries, so that code written for them needs little or no
change. This page says for each what stays the same, what differs and why. Checked on 2026-12-24 against the versions
named below; [api-conventions.md](api-conventions.md) has the sources.

| Coming from | Use | Change |
|---|---|---|
| [mem0](#mem0), open source, Python 2.x and Node.js 3.x | `memoryd.compat.mem0`, `memoryd/compat/mem0` | the import |
| [LangGraph and LangMem](#langgraph-and-langmem) | `memoryd.integrations.langgraph` | the constructor of the store |
| [LangChain](#langchain) | `memoryd.integrations.langchain` | the constructor |
| [LlamaIndex](#llamaindex) | `memoryd.integrations.llama_index` | the constructor |
| [OpenAI Agents SDK](#openai-agents-sdk), Python | `memoryd.integrations.openai_agents` | the constructor of the session |
| [Anthropic's memory tool](#anthropics-memory-tool) | `memoryd.integrations.anthropic`, `memoryd/integrations/memory-tool` | the handler |
| [Zep, Graphiti, Letta](#zep-graphiti-and-letta) | the API of memoryd | the calls, see the tables |
| [MCP reference memory server](#the-mcp-reference-memory-server) | `memoryd mcp` | the names of the tools |
| [Version 0.1 of memoryd](#version-01-of-memoryd) | the same files | none for most programs |

In Python the frameworks are optional: `pip install "memoryd[langgraph]"` installs the one of that name. The extras are
`anthropic`, `langchain`, `langgraph`, `llama-index` and `openai-agents`. The mem0 interface needs neither an extra nor
mem0.

## What differs everywhere

- **No model of its own.** memoryd calls no language model and no embedding model. What you add is what is stored, word
  for word, apart from the secrets named below. Facts written by a model need a model of yours, and so does the search
  by meaning.
- **Search matches words, unless you bring an embedder.** A question finds a memory that shares words with it. "What do
  you know about me?" shares none with "I love climbing". Names and concrete words work, and stems count: "climbs" finds
  "climbing". With an `embedder` the mem0 interface compares vectors too, and the retrievers through `to_query`. The
  other interfaces match words.
- **Scores** are the share of the query's words an item has, from 0 to 1, where rare words weigh more. With an embedder
  the similarity counts if it is higher. A threshold tuned for cosine similarities has to be chosen again. The order
  depends on more than this score, so scores need not fall from one result to the next.
- **Common words.** How rare a word is depends on the whole file, so on the memories of all users in it. A word that is
  in most memories selects little.
- **At most 10,000 results.** That is the highest limit of a search, and what is asked for beyond it is left out. Lists
  have no limit.
- **Users.** Interfaces with user ids keep all users in one store. The ids are the levels of a collection, such as
  `mem0/items/user_id=noor/agent_id=diet`, and a search for one user never returns anything of another. Only the word
  statistics are common. For tenants that must not share a file, open one store for each.
- **Secrets** in common formats are replaced before storing. Pass `Options(redaction="off")` to store everything as it
  is.
- **Deleting** removes the text from the file, including earlier versions of it.

## mem0

Checked against `mem0ai` 2.2.1 (Python) and 3.3.1 (Node.js). The interface is that of the open-source `Memory` and
`AsyncMemory`, not that of the hosted `MemoryClient`.

```python
from memoryd.compat.mem0 import Memory  # was: from mem0 import Memory

m = Memory()
messages = [
    {"role": "user", "content": "Hi, I'm Noor. I love climbing and chess."},
    {"role": "assistant", "content": "Hey Noor! I'll remember your hobbies."},
]
m.add(messages, user_id="noor", metadata={"topic": "hobbies"})

for result in m.search("Does Noor play chess?", filters={"user_id": "noor"}, top_k=1)["results"]:
    print(result["memory"], result["metadata"])
m.close()
```

```text
Hi, I'm Noor. I love climbing and chess. {'topic': 'hobbies'}
```

```js
import { Memory } from 'memoryd/compat/mem0' // was: from 'mem0ai/oss'

const memory = new Memory()
await memory.add("I never liked the coast, but I love mountains.", { userId: 'noor' })
const { results } = await memory.search('Which mountains?', { filters: { user_id: 'noor' } })
console.log(results[0].memory)
await memory.close()
```

```text
I never liked the coast, but I love mountains.
```

The store is the file `memory.db` in the current folder. Another path goes to the constructor, as in `Memory("mem0.db")`
and `new Memory('mem0.db')`, or into the variable `MEMORYD_STORE`.

**The same:** the methods `add`, `search`, `get`, `get_all`, `update`, `delete`, `delete_all`, `history`, `reset` and
`close`, their parameters, and the keys and types of what they return; `user_id`, `agent_id` and `run_id`, given to
`add` and `delete_all` directly and to `search` and `get_all` in `filters`; the operators and `AND`, `OR` and `NOT` in
filters; `threshold`, `top_k` and expiration dates. A test runs the same calls against both and compares the shapes.

**Different:**

| mem0 | memoryd | Why |
|---|---|---|
| `add` has a model extract facts (`infer=True` is the default). | Every message becomes a memory as it is, as with `infer=False`. `infer=True` is an `UnsupportedError`, unless you pass an `extractor`. | No model is called. |
| `search` compares embeddings, and words where the vector store can. | Words, and vectors if you pass an `embedder`. | No model is called on its own. |
| `search` returns the nearest memories, whatever they are about. | Without an embedder a question can share no word with any memory. Then it returns the memories changed most recently, with the score 0. | The quickstart asks "What do you know about me?". A `threshold` above the default 0.1 turns this off. |
| `history` of a deleted memory still has its text. | It is empty. Before the deletion it has every version. | Deleted text has to be gone. |
| `Memory(config)` and `from_config` choose models and databases. | Both take `path`, `extractor`, `embedder` and `options`. A setting of mem0 is an `UnsupportedError`. | There is nothing to choose, and ignoring a setting would hide that. |
| `prompt`, `memory_type="procedural_memory"` | `UnsupportedError` | They instruct a model. |
| `rerank=True` uses the configured reranker. | Changes nothing, as in mem0 without a reranker. | There is none. |
| `explain=True` adds the scores of mem0. | Adds `fused`, `evidence`, `similarity` and `confidence`. | The ranking works differently. |
| A missing field and `ne`, `nin` or `"*"`: depends on the vector store. | A condition on a field that a memory does not have is false. | One rule, the one of the pgvector store of mem0. |
| `Mem0ValidationError` for some wrong arguments. | `ValueError`; in Node.js an `Error`, as in mem0. | mem0 does not have to be installed. |
| Unknown arguments of `search` and `get_all` are ignored. | `TypeError` (Python). | Finds `limit`, which is `top_k` since 2.0. |

**Your own model** writes the memories if you pass a function. It gets the messages without those of the role `system`:

```python
from memoryd.compat.mem0 import Memory


def extract(messages):  # Call your model here.
    return ["Noor plays chess"] if "chess" in messages[0]["content"] else []


with Memory("facts.db", extractor=extract) as m:
    m.add("I started to play chess again", user_id="noor")
    [memory] = m.get_all(filters={"user_id": "noor"})["results"]
    source = m.store.document(memory["id"]).metadata["_memoryd"]["messages"]
    print(memory["memory"], "|", m.store.turns(source)[0].text)
```

```text
Noor plays chess | I started to play chess again
```

The messages are kept as a conversation of the store, and the metadata of the document names it. They stay when a single
memory is deleted, and go with `delete_all` and `reset`. In `AsyncMemory` and in Node.js the function can be
asynchronous.

**Your own embedder** adds the search by meaning. It has a `model`, the name of the model with its revision, and two
methods, `embed_passages` and `embed_query`, in Node.js `embedPassages` and `embedQuery`:

```python
from array import array

from memoryd.compat.mem0 import Memory


class Embedder:  # Call your model here. This one knows a single thing.
    model = "colours@1"

    def embed_query(self, text):
        return array("f", [1, 0] if "red" in text or "crimson" in text else [0, 1])

    def embed_passages(self, texts):
        return [self.embed_query(text) for text in texts]


with Memory("meaning.db", embedder=Embedder()) as m:
    m.add("The door is crimson", user_id="noor")
    m.add("It rains a lot", user_id="noor")
    for result in m.search("Is anything red?", filters={"user_id": "noor"})["results"]:
        print(result["memory"], result["score"])
```

```text
The door is crimson 1.0
```

A memory is found if its words or its vector reach the `threshold`. That is a limit for the `score`, as in mem0, and not
for how sure memoryd is of a result: `explain=True` shows that as `confidence`, which has a scale of its own up to 0.5,
so 0.1 means far more there. With real models unrelated texts have a similarity of 0.1 to 0.7, so choose a threshold for
yours. Every `add` and `update` gives whatever has no vector yet one, also what else is in the store. If the embedder
fails the call does too; the memory is stored, and gets its vector with the next one.

**You gain** a single file, no calls to a model or an embedding service when adding or searching, the original words,
and the rest of memoryd through `m.store`. **You lose** the consolidation of what was said into facts, unless your
extractor does it, and an embedding model that is already set up.

Existing memories can be copied through the interface:

```python
for item in old.get_all(filters={"user_id": "noor"}, top_k=100_000)["results"]:
    new.add(item["memory"], user_id="noor", metadata=item.get("metadata"), infer=False)
```

They get new ids, and their history and times start again.

## LangGraph and LangMem

Checked against `langgraph` 1.3.6 with `langgraph-checkpoint` 4.4.2, and `langmem` 0.0.30. `MemorydStore` is a
`BaseStore`: pass it to `compile(store=...)`. The tools of LangMem work with it.

```python
from memoryd import Store
from memoryd.integrations.langgraph import MemorydStore

with Store.open("memory.db") as file:
    store = MemorydStore(file)  # was: InMemoryStore(index={...})
    store.put(("users", "noor"), "food", {"text": "I love pizza", "kind": "preference"})
    [item] = store.search(("users",), query="Who loves pizza?", filter={"kind": "preference"})
    print(item.namespace, item.key, item.value["text"])
```

```text
('users', 'noor') food I love pizza
```

**The same:** `put`, `get`, `search`, `delete`, `list_namespaces`, `batch` and their asynchronous forms; prefixes and
wildcards of namespaces; the operators of `filter`; `Item` and `SearchItem`. A test compares the answers with those of
`InMemoryStore`.

| LangGraph | memoryd | Why |
|---|---|---|
| `index={"dims", "embed", "fields"}` | `fields=[...]`, and no embeddings | Search matches words. |
| A search with a query ranks all items. | It returns only items that share words with the query. | An unrelated item is no answer. |
| `fields=["$"]` takes the whole value as JSON. | It takes the texts and numbers in it. | The names of the fields would be found too. |
| `ttl`, where a store supports it | `NotImplementedError`, as in every store without support | Items do not expire. |
| Fields of a value keep their order. | They come back sorted by name. | So does the JSON of a store. |

Items without a query come most recently updated first. Checkpointers are something else: they save the state of a
thread, and memoryd has none.

## LangChain

Checked against `langchain-core` 1.9.6.

```python
from memoryd import Document, Query, Store
from memoryd.integrations.langchain import MemorydRetriever

with Store.open("memory.db") as store:
    store.put_document(Document("retries.md", "Payments are retried three times.", title="Retry policy"))
    retriever = MemorydRetriever(store=store, to_query=lambda text: Query(text, limit=5))
    for document in retriever.invoke("How often do we retry payments?"):
        print(document.id, "|", document.metadata["title"], "|", document.page_content)
```

```text
doc:retries.md#0 | Retry policy | Payments are retried three times.
```

`to_query` makes the query from the text, so a limit, a filter, a budget or a vector go there. The metadata has where a
hit comes from, its `evidence`, `similarity` and `confidence`. For results only when memoryd is sure enough, use
`Query(text, min_confidence=0.01)`.

`MemorydChatMessageHistory(session_id, store)` keeps the messages of a session as the turns of a conversation, with
their tool calls. LangChain has deprecated the base class and `RunnableWithMessageHistory` in favour of the
checkpointers of LangGraph, so use it for code that has it already.

## LlamaIndex

Checked against `llama-index-core` 0.14.26.

```python
from memoryd import Document, Store
from memoryd.integrations.llama_index import MemorydRetriever

with Store.open("memory.db") as store:
    store.put_document(Document("retries.md", "Payments are retried three times.", title="Retry policy"))
    for node in MemorydRetriever(store).retrieve("How often do we retry payments?"):
        print(node.node_id, "|", node.metadata["title"], "|", node.text)
```

```text
doc:retries.md#0 | Retry policy | Payments are retried three times.
```

The retriever takes the same `to_query`. The score of a node can be `None` for an entity. The memory classes of
LlamaIndex manage the context window of an agent; memoryd has no counterpart, but the retriever can serve inside one.

## OpenAI Agents SDK

Checked against `openai-agents` 0.30.0.

```python
import asyncio

from memoryd import Filter, Query, Store
from memoryd.integrations.openai_agents import MemorydSession


async def main():
    with Store.open("memory.db") as store:
        session = MemorydSession("noor-1", store)  # was: SQLiteSession("noor-1", "sessions.db")
        await session.add_items([{"role": "user", "content": "My flight leaves from Port Ellery"}])
        print(await session.get_items())
        # Runner.run(agent, "...", session=session) works as with any other session.
        [hit] = store.search(Query("flight", filter=Filter(collections=[session.collection])))
        print(hit.text)


asyncio.run(main())
```

```text
[{'content': 'My flight leaves from Port Ellery', 'role': 'user'}]
My flight leaves from Port Ellery
```

Items come back unchanged, apart from the order of their fields and secrets that the redaction has replaced: open the
store with `Options(redaction="off")` if the model has to see those again. The items are the turns of a conversation, so
a hit has its role, and `store.open_item` shows what was said before and after it. The text of messages is searched,
that of tool calls and reasoning is only kept. You gain a search over all sessions. The additional methods of other
sessions, such as branches or usage statistics, are not there.

## Anthropic's memory tool

Checked against the documentation of `memory_20250818`, `anthropic` 2.25.0 (Python), `@anthropic-ai/sdk` 1.25.0 and
`@ai-sdk/anthropic` 4.0.128. The files under `/memories` are documents of a store, in a collection you name for each
user.

```python
from memoryd import Query, Store
from memoryd.integrations.memory_tool import MemoryFiles

with Store.open("memory.db") as store:
    files = MemoryFiles(store, collection="noor")
    print(files.execute({"command": "create", "path": "/memories/contact.md", "file_text": "Prefers email."}))
    print(store.search(Query("email"))[0].title)
```

```text
File created successfully at: /memories/contact.md
contact.md
```

`execute` takes the `input` of a `tool_use` block. With an SDK, pass the tool to its runner:

```python
from memoryd.integrations.anthropic import MemorydMemoryTool  # or AsyncMemorydMemoryTool

client.beta.messages.tool_runner(tools=[MemorydMemoryTool(store, collection="noor")], ...)
```

```js
import { MemoryFiles } from 'memoryd/integrations/memory-tool'

const files = new MemoryFiles(store, 'noor')
betaMemoryTool(files) // the Anthropic SDK
anthropic.tools.memory_20250818({ execute: files.execute }) // the Vercel AI SDK
```

All six commands and their texts are those of the documentation. `create` refuses to overwrite a file, which is the
documented reference behaviour. A path that leaves `/memories`, also an encoded one, is refused. There are no empty
directories and no images. You gain a search over the files, and one file to back up instead of a folder.

## Zep, Graphiti and Letta

These have no interface here, because what they are used for is done by a model: Zep and Graphiti build a graph from
episodes, and Letta is a runtime in which agents edit their memory. The calls have these counterparts.

| Zep Cloud 4.2, Graphiti 1.0 | memoryd | Difference |
|---|---|---|
| `thread.add_messages(thread_uuid, messages)` | `put_turns(conversation, turns)` | No facts are extracted. |
| `add_episode(name, episode_body, ...)` | `put_document`, `put_turns` | The same. |
| `add_triplet(...)` | `observe([Observation(...)])` | You state the relation as a name. |
| `search(query, group_ids=...)`, `graph.search_edges(...)` | `search(Query(...))`, `neighbors(entity)` | Hits are text and entities, not edges with a generated sentence. |
| `thread.get_context(thread_uuid)` | `context(query)` | Text for a prompt from the hits of a query, in the original words. |
| `valid_at`, `invalid_at` of an edge | `valid_from`, `valid_to` of an `Edge` | A newer fact ends an older one for relations declared as a state, by rule and not by a model. |
| `group_id`, a graph for each user | a collection, or a store for each user | |
| `remove_episode(episode_uuid, group_id)`, `thread.delete(thread_uuid)` | `delete_source(id)` | Also deletes the facts found in it. |

| Letta client 1.12 | memoryd | Difference |
|---|---|---|
| `agents.passages.create(agent_id, text=...)` | `put_document` | You choose the id. |
| `agents.passages.search(agent_id, query=...)` | `search(Query(...))` | Words instead of embeddings. |
| `agents.passages.delete(memory_id, agent_id=...)` | `delete_source(id)` | |
| `blocks`, text that is always in the prompt | `document(id)` | Read it and put it into the prompt yourself. |

## The MCP reference memory server

`@modelcontextprotocol/server-memory` keeps entities, observations and relations in a JSON Lines file. `memoryd mcp` has
other tools, described in [mcp.md](mcp.md), so a prompt that names the tools of the reference server has to be changed:

| `server-memory` 2.2.4 | `memoryd mcp` |
|---|---|
| `create_entities`, `create_relations`, `add_observations` | `memory_observe`, or `memory_add` for text |
| `search_nodes` | `memory_search` |
| `open_nodes` | `memory_entity` |
| `delete_entities` | `memory_forget` |
| `delete_observations`, `delete_relations` | delete the source of the fact with `memory_forget`, or a single fact with `delete_observation` of the API |
| `read_graph` | no counterpart; a search with a budget instead of the whole graph |

## Version 0.1 of memoryd

Version 0.2 opens a store of version 0.1 and brings it up to date, from schema version 3 to 6. That happens when the
store is opened for the first time, by any command and by any program with the library, in two transactions: the first
one changes the tables, the second one builds the text index again. With 200,000 turns it took about 5 seconds (measured
once, not recorded). A process that is stopped in the middle leaves either the old store, or the new one without its
index, which is built when the store is opened the next time.

1. **Keep a copy.** `memoryd backup before.db` with version 0.1, or a copy of the file while nothing has it open.
   Version 0.1 refuses the file after the upgrade, and it cannot read an export of version 0.2.
2. **Stop every process of version 0.1** that has the store open: servers, agents, applications. One that goes on can
   still read, but its writes fail with "no such function: memoryd_hints".
3. **Open the store** with version 0.2, for example with `memoryd stats`.

Nothing in the store is lost or changes its reference, and vectors stay. What a search finds in English is the same,
except that `inject` brings up more, see the [changelog](../CHANGELOG.md). In German, Dutch, Danish, Norwegian and
Swedish it finds more.

Version 0.2.2 does the same with stores of 0.2.0 and 0.2.1, to schema version 7, because it tells the language of every
passage. A store that was set to English alone, which was the default, is then searched in all languages; `languages set
en` restores that. Those versions refuse the file afterwards, and cannot read an export of version 0.2.2.

`memoryd mcp --read-only` does not upgrade a store and ends with an error, because it promises not to write. From version
0.2.1 `--no-upgrade` does the same for every command. A program can ask for it with `Options::upgrade(false)` in Rust,
`upgrade: false` in Node.js and `Options(upgrade=False)` in Python.
