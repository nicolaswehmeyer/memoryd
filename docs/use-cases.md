# Use cases

Eight things memoryd can be used for today, each with a small example. The commands and programs run as shown, with
version 0.2. Those that read `tests/fixtures` use the invented notes of this repository, from its root directory. The
time of a document is that of its file, so yours will differ from the ones shown.

The packages for Python and Node.js are built [from source](../bindings/python/README.md#install-from-source) until they
are published.

## Project memory for a coding agent

A coding agent starts every session without knowing what was decided in the last one. With `memoryd mcp` it has a memory
of the project: it stores decisions with their reasons, finds them again, and can open what stood around them. The store
can begin with the notes a project already has.

```sh
memoryd --store project.db add tests/fixtures/notes/work --collection docs
claude mcp add --scope project --transport stdio memoryd -- memoryd --store "$PWD/project.db" mcp
```

The second command is for Claude Code; [other clients](mcp.md#client-configuration) use a configuration file. With
`--read-only` after `mcp` an agent can search and not change anything. Several agents can use one store, each with a
server of its own.

## A personal assistant on the device

An assistant can keep whole conversations word for word. The whole log can be passed again after every message: a turn
with a time is stored only once. `context` gives the model the parts that belong to a question.

```python
from datetime import datetime, timezone

from memoryd import Store, Turn

log = [
    Turn("user", "My flight to Lisbon is on Friday.", time=datetime(2026, 3, 4, 9, 0, tzinfo=timezone.utc)),
    Turn("assistant", "Noted. Do you need a hotel?", time=datetime(2026, 3, 4, 9, 1, tzinfo=timezone.utc)),
    Turn("user", "No, I stay with my sister.", time=datetime(2026, 3, 4, 9, 2, tzinfo=timezone.utc)),
]

with Store.open("assistant.db") as store:
    store.put_turns("chat-1", log[:2])
    print(store.put_turns("chat-1", log).added)  # the whole log again: only the new turn is stored
    print(store.context("Where do I stay when I fly to Lisbon?").text)
```

```text
1
## Conversation, Wednesday, 2026-03-04
user: My flight to Lisbon is on Friday.
assistant: Noted. Do you need a hotel?
user: No, I stay with my sister.
```

## A private and a shared memory, in German

An assistant that knows a person has things nobody else may read. Two files keep them apart, and a search over both says
which one a hit is from. The order of the hits of the shared store does not depend on what is in the private one; how
many of them fit does, and so does their fused score. The language of every text is told by its words. In German a word
also finds the compounds it is a part of, if the other part is a word of the store or the question too: `Miete` and
`Vertrag` the `Mietvertrag`.

```python
from memoryd import Federation, Hint, ItemOrigin, Query, Store, Turn

with Store.open("family.db") as family, Store.open("mira.db") as mira:
    family.put_turns("chat", [Turn("user", "Der Mietvertrag läuft bis September.", author="Olin", key="m-1")])
    mira.put_turns("chat", [Turn("user", "Ich will im Herbst ausziehen.", author="Mira", key="m-2")])
    # Words a program or a model found for this turn. They are searched and never shown.
    turn = mira.turn("chat", "m-2").reference
    mira.put_hints([Hint(ItemOrigin(turn), "Umzug, Kündigung, Wohnung, Vertrag")])

    both = Federation({"family": family, "mira": mira})
    for hit in both.search(Query("Wann endet der Vertrag für die Miete der Wohnung?")):
        print(hit.store, hit.key, hit.text)

    # While somebody types.
    family.set_typeahead(True)
    print([hit.key for hit in family.search(Query("miet sep", mode="typeahead"))])
```

```text
mira m-2 Ich will im Herbst ausziehen.
family m-1 Der Mietvertrag läuft bis September.
['m-1']
```

The same store from the command line and for an MCP client:

```sh
memoryd --store family.db import-chat chat.jsonl
memoryd --store family.db search "Vertrag für die Miete"
memoryd --store family.db search "Kündigung" --also mira=mira.db
claude mcp add --scope user --transport stdio family -- memoryd --store "$PWD/family.db" mcp
```

Settings that make a difference for text that is not English:

| Setting | For German notes and chats |
|---|---|
| `languages` | Nothing to set. A list such as `["de", "en"]` restricts a store in which the guess goes wrong. |
| Hints | The largest gain there was for questions in other words, see [decisions.md](decisions.md#hints-are-a-column-of-the-index-and-never-part-of-a-result). |
| Vectors | The model `compact`, or `static` where memory is scarce, in the background. Not `english`. |
| `set_min_similarity` | Leave it to the model at first. With `multilingual` and short notes 0.85 instead of 0.875. |
| `inject_gate_short` | 0.6 by default. Raise it to 0.67 if context nobody asked for comes up too often. |

The same holds for the other languages with a stemmer; compounds are found in Danish, Dutch, German, Norwegian and
Swedish. Measure on your own questions before you change a threshold: the values come from small invented notes.

## Content in several languages

One store can have notes in English, German and Spanish. Names, codes and identifiers find a note in any of them; other
words only find notes in their own language. Two ways lead across:

- **A multilingual model**, `compact` or `multilingual`, when somebody asks. In mode `inject` it hardly does: of 14
  questions in another language than their note, `compact` brought up 2 and `multilingual` none.
- **Phrasings**, where a model is in the loop anyway: it writes the question in the other languages, and
  `Query("Wann muss ich zum Zahnarzt?", phrasings=["When is the dentist appointment?"])` finds the English note, in
  both modes.

Context that nobody asked for has no model before it that could translate. There [hints](cli.md#hints) in the other
languages help, which are written when a note is stored.

## A support or sales assistant with a store for each customer

One file for each customer keeps their data apart, also in the statistics a search uses. A request to delete can concern
one conversation or all data of a customer.

```python
from pathlib import Path

from memoryd import Store, Turn

folder = Path("customers")
folder.mkdir(exist_ok=True)

with Store.open(folder / "c-1042.db") as store:
    store.put_turns("ticket-7", [Turn("user", "The scanner stops after ten pages.")])
    store.put_turns("ticket-8", [Turn("user", "Please send invoices to the Harlow office.")])

    deleted = store.delete_source("ticket-7")  # one conversation
    print(deleted.turns, deleted.purged)
    print(store.search("scanner pages"))

(folder / "c-1042.db").unlink()  # everything about this customer
```

```text
1 True
[]
```

`purged` says that the text is in none of the files of the store any more. Copies made earlier with `backup` or `export`
have to be deleted too.

## An internal knowledge assistant, on-premises or without a network

Documents stay on the machine that searches them. For search by meaning, build the tool with the feature `models`, get
the model where there is a network, and take the folder to the machine that has none:

```sh
export MEMORYD_MODELS="$PWD/models"
memoryd models download english
```

There, with the folder in place, nothing needs the network:

```console
$ memoryd add tests/fixtures/notes/work | tail -1
added      style-guide.md  1 passage

$ memoryd embed
22 passages embedded with bge-small-en-v1.5@int8-ea104dac

$ memoryd search "Who gets it without paying?" --limit 1
doc:pricing.md#0  Pricing  2026-03-01 09:00
  # Pricing

  A seat costs 29 crowns a month. Harbours with more than a hundred seats get a fifth off. Museums and rescue stations use Heron for free; ask Mira before promising that to anybody else.

  We tried a price per ship in the spring and gave it up. Customers could not predict their bill.
```

By words alone another note comes first for this question. For text in other languages than English there is a second
model, [`multilingual`](cli.md#search-by-meaning). memoryd has no user accounts; who may read a store is decided by who
may read the file.

## A store for an agent framework, without a server

A LangGraph agent gets long-term memory from a `BaseStore`. This one is a file. It needs LangGraph, which the extra
`langgraph` installs; in `bindings/python` that is `uv pip install -e ".[langgraph]"`.

```python
from memoryd import Store
from memoryd.integrations.langgraph import MemorydStore

with Store.open("agent.db") as file:
    store = MemorydStore(file)  # pass it to compile(store=...)
    store.put(("users", "noor"), "food", {"text": "I love pizza"})
    print(store.search(("users",), query="Who loves pizza?")[0].value["text"])
```

```text
I love pizza
```

Code written for the open-source version of mem0 changes the import:

```python
from memoryd.compat.mem0 import Memory  # was: from mem0 import Memory

m = Memory("mem0.db")
m.add("I love climbing and chess.", user_id="noor")
for result in m.search("Does Noor play chess?", filters={"user_id": "noor"})["results"]:
    print(result["memory"])
m.close()
```

```text
I love climbing and chess.
```

[migrating.md](migrating.md) has the other frameworks and what behaves differently.

## Edge and offline devices

The command line tool is one program without a runtime, and the library builds into a Rust program. Neither needs a
model or a network. A store can be copied while it is in use, and moved between systems as text. The sizes are those of
the store from [the knowledge assistant](#an-internal-knowledge-assistant-on-premises-or-without-a-network) above, with
its vectors:

```console
$ memoryd backup copy.db | tail -1
size           224 KiB

$ memoryd export notes.jsonl | tail -1
size           224 KiB

$ memoryd --store other.db import notes.jsonl | tail -1
size           224 KiB
```

There is no sync between devices. An import needs a new store, so two stores are not merged.

## Research notes in which every fact names its source

A fact in the graph can point to the passage it was found in. So it can be checked later, and it is deleted together
with its source.

```console
$ memoryd --store research.db add tests/fixtures/notes/work/incident-march.md
added      incident-march.md  1 passage

$ memoryd --store research.db relation declare caused_by state
caused_by  state

$ memoryd --store research.db observe --subject "March incident" --relation caused_by --value "expired certificate" --at 2026-03-14 --source doc:incident-march.md#0
1 fact stored
new entities: March incident

$ memoryd --store research.db entity history "March incident" caused_by
entity:March incident  caused_by  expired certificate  since 2026-03-14  seen once  weight 1.00
  2026-03-14 00:00  doc:incident-march.md#0

$ memoryd --store research.db delete incident-march.md
deleted 1 passage, 1 fact, 1 entity
```
