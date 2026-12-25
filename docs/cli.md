# The command line

`memoryd` stores and searches a memory from the shell. Every command calls the library and adds nothing to it but
reading files and formatting. `memoryd <command> --help` lists all options.

The examples use the corpus in `tests/fixtures`, copied to a directory with its `notes` and `conversations`. The outputs
are what the commands printed, in this order, on one store.

## Conventions

- **Store.** `--store <FILE>`, else the variable `MEMORYD_STORE`, else `./memory.db`. `add`, `import-chat`, `observe`,
  `relation declare`, `entity put`, `import` and `mcp` create it; the other commands fail if it does not exist. While no
  command or server is running, the store is that one file.
- **Languages.** Every text is taken for the language it is written in. To allow only some, the commands that create a
  store, except `import`, take `--languages <CODES>`, such as `de,en`, or the variable `MEMORYD_LANGUAGES`. An export
  brings its own setting. If a store that exists has another one, a command with `--languages` ends with an error and
  stores nothing; with the variable it goes on and says so on stderr. [`languages set`](#languages) changes it.
- **Output.** Text for people by default, coloured only on a terminal and not when `NO_COLOR` is set. References such as
  `doc:work/pricing.md#0` can be pasted into `memoryd open`; quote them if they contain spaces. Times are UTC.
- **JSON.** `--json` prints one JSON document on one line, or one per line for lists. See [JSON output](#json-output).
- **Times** given as arguments are a date (`2026-03-01`, its start in UTC) or RFC 3339 (`2026-03-01T09:30:00+01:00`).
- **Older stores.** Every command that opens a store of an older version upgrades it, those that only read as well:
  `search`, `stats` and `export` among them, and `search --also` the further ones. The older version cannot read the
  file afterwards. With `--no-upgrade` a command ends with an error instead and leaves the file as it is;
  `mcp --read-only` always does. [migrating.md](migrating.md#version-01-of-memoryd) has the steps.
- **Exit codes.** 0 for success, also when a search finds nothing; 1 for an error; 2 for wrong arguments. An error is
  one line on stderr.

## Storing

### add

Stores Markdown and text files. A directory is read recursively: files ending in `.md`, `.markdown` or `.txt`, without
hidden files and symbolic links. A file named directly can have any ending but must be UTF-8.

The id is the path relative to the directory given, or the file name if the file itself was given; `--root` makes ids
relative to another directory. The title is the first heading, and the time is when the file was last changed. The
examples on this page show `2026-03-01 09:00` for the notes; yours will show the time of your files.

```console
$ memoryd add notes | head -3
added      home/allotment.md  1 passage
added      home/bicycle.md  1 passage
added      home/birthdays.md  1 passage
```

Adding again replaces what changed; `unchanged` refers to the text, while title, collection and time are always updated.
A file that has disappeared is not deleted from the store.

```console
$ memoryd add notes | head -2
unchanged  home/allotment.md  1 passage
unchanged  home/bicycle.md  1 passage
```

`--collection <NAME>` files the documents under a label to filter by. Adding a document again without it removes the
label.

```console
$ memoryd add --root notes notes/home --collection home | tail -1
updated    home/taxes.md  1 passage, new title, collection or time
```

`--metadata KEY=VALUE` keeps something with the documents, to filter by and to get back with `search --with-metadata`.
The value is JSON, or a text without quotes. Like the collection it goes when a document is added again without it.

```console
$ memoryd add --root notes notes/home/bread.md --collection home --metadata author=Olin
updated    home/bread.md  1 passage, new title, collection or time
```

A file that cannot be read or stored is reported on stderr, the others are stored, and the exit code is 1.

### import-chat

Stores conversations from JSON Lines, one turn per line, from a file or from stdin with `-`:

```json
{"conversation": "standup", "role": "user", "text": "The export is slow again.", "author": "Mira", "time": "2026-03-02T09:00:00Z", "title": "Standup", "collection": "work"}
```

`conversation`, `role` and `text` are required. Other fields than these are an error, and a malformed line stores
nothing. `metadata` can hold any JSON to keep with the turn, and `conversation_metadata` with the conversation. A turn
with a `time` that is already stored is skipped, so a growing log can be imported again; a turn without a time is added
every time. `key` is an id of your own for the turn, unique within its conversation: a turn with a known key is
recognised by it, and replaced if it says something else now. `--replace` makes each conversation consist of exactly the
turns in the file, for a log that was edited or shortened.

The corpus has one file per conversation without the field `conversation`, so it is added here:

```console
$ sed 's/^{/{"conversation": "leak", "title": "Kitchen leak", /' conversations/home/leak.jsonl | memoryd import-chat -
added      leak  3 turns
```

### observe

Stores facts in the graph. One fact comes from flags; subject and object entities are created if they do not exist:

```console
$ memoryd observe --subject Mira --relation lives_in --value "Port Ellery" --at 2024-05-01
1 fact stored
new entities: Mira
```

`--source` names the item or source a fact was found in. The fact is deleted together with it.

```console
$ memoryd observe --subject Mira --relation works_on --entity Heron --source work/heron-overview.md
1 fact stored
new entities: Heron
```

Without flags the facts are read from stdin as JSON Lines, in the form the library uses. Either all are stored or none:

```console
$ echo '{"subject": "Mira", "relation": "lives_in", "object": {"value": "Quillhaven"}, "at": "2026-02-01T00:00:00Z", "source": {"item": "turn:leak#0"}}' | memoryd observe
1 fact stored
```

`object` is `{"value": "…"}` or `{"entity": "<id>"}`. `at`, `weight` and `source` are optional; `source` is
`{"item": "<reference>"}` or `{"source": "<id>"}`.

`--remove` deletes the fact with exactly these values instead, `--at` included. `entity history` shows them.

### relation

Declares what a relation means. In a `state` a newer fact replaces the older one. Of an `event` every fact counts and
fades with a half-life. An undeclared relation is an event with a half-life of 365 days. A declaration also applies to
facts already stored.

```console
$ memoryd relation declare lives_in state
lives_in  state
```

```console
$ memoryd relation declare met event --half-life 90
met  event  half-life 90 days
```

```console
$ memoryd relation list
lives_in  state
met       event  half-life 90 days
```

## Searching and reading

### search

```console
$ memoryd search "How often is a failed card charge retried?" --limit 1
doc:work/retry-policy.md#0  Payment retry policy  2026-03-01 09:00
  # Payment retry policy

  Failed card charges are retried three times: after one minute, after ten minutes and after two hours. A decline with the code `DO_NOT_HONOR` is never retried, because the bank will not change its mind.

  The delay lives in `charge_backoff` in `billing/config.toml`. Raising the number of attempts above three needs a word with Tess first, since the processor charges us per attempt.
```

Prints the best hits first, and nothing when nothing is good enough. `--budget` limits the text of all hits together,
and without `--limit` there are as many hits as fit. `--no-budget` cuts nothing and returns ten hits unless `--limit`
says otherwise. `--per-source` limits the passages of one source. The defaults are those of the library:

```console
$ memoryd search -h
Search documents, conversations and the graph

Usage: memoryd search [OPTIONS] <QUERY>

Arguments:
  <QUERY>  A question or keywords

Options:
      --phrasing <TEXT>              The same question in other words or another language; can be repeated, up to 7 times. The best match with any counts
      --mode <MODE>                  ask: a good part of what the query says is enough; inject: a hit must contain most of it, for context nobody asked for; typeahead: every word is the start of one, see `memoryd typeahead` [default: ask]
      --budget <CHARS>               Most characters of text to return, all hits together [default: 4000]
      --no-budget                    Cut no hit, however long they are together; without --limit the first ten
      --limit <N>                    Most hits to return; without it as many as fit into the budget
      --per-source <N>               Most passages of the same source [default: 8]
      --min-evidence <SHARE>         How much of the query a hit must contain, from 0 to 1; replaces the threshold of the mode
      --min-confidence <CONFIDENCE>  How sure a hit must be, from 0 to 0.5. 0.01 leaves out what is hardly about the question; higher values also lose answers
      --kind <KIND>                  Only this kind; can be repeated [possible values: document, turn, entity]
      --collection <NAME>            Only this collection; can be repeated
      --collection-prefix <NAME>     Only this collection and those below it, as in mira and mira/planner; can be repeated
      --metadata <KEY=VALUE>         Only sources and turns with this value in their metadata; can be repeated, then all must match
      --after <TIME>                 Only items from this time on: a date or an RFC 3339 time
      --before <TIME>                Only items from before this time
      --recent <N>                   Add up to N of the most recently updated sources, whatever they are about
      --recent-collection <NAME>     Take these from this collection and those below it first; can be repeated
      --with-metadata                Add the metadata of source and turn to every hit; shown with --json
      --also <NAME=FILE>             Search this store as well, under a name for its hits; can be repeated. The hits of --store are called main
      --shared-statistics            Count how rare a word is over all stores together. The order of the hits of one store then tells how common a word is in the others
      --context                      Print one text for a prompt: hits by conversation and day, with speakers and the dates behind words like last week
      --store <FILE>                 The store file [env: MEMORYD_STORE] [default: ./memory.db]
      --json                         Print JSON: one document, or one per line for lists
      --no-upgrade                   Leave a store of an older version as it is, and fail, instead of upgrading it
  -h, --help                         Print help (see more with '--help')
```

`--mode ask` is lenient, for a question somebody asked: a hit needs a good part of what the query says. `--mode inject`
is strict, for context nobody asked for: a hit must contain most of what the query says, or most of its rarest words
when the query is long. `--min-evidence <SHARE>` replaces the threshold of the mode with a share of the query from 0 to
1, where rare words weigh more than common ones. `--min-confidence 0.01` leaves out what is hardly about the question,
so that nothing comes back rather than something beside the point; higher values also lose answers.

```console
$ memoryd search "card charge refunds" --min-evidence 0.9
```

`--phrasing <TEXT>` asks the same question again, in other words or in another language, up to seven times. Every
phrasing is searched on its own and has to be good enough on its own; the best match with any of them counts, and with
`--json` the field `phrasing` says which one it was. A search takes as long as one for each. Words do not cross
languages, so this is how a question reaches a note in another one without a model.

A time in the question, such as `in March` or `two weeks ago`, is no filter: what is from then or from shortly after
comes earlier.

Filters: `--kind document|turn|entity` and `--collection` can be repeated; `--after` and `--before` limit the time.
`--collection-prefix mira` lets the collections `mira` and `mira/planner` through and not `mirabel`.
`--metadata KEY=VALUE` lets sources and turns through that have this value in their metadata; the value is JSON, or a
text without quotes.

```console
$ memoryd search "dishwasher" --kind turn --before 2026-05-01
turn:leak#0  Kitchen leak  user  2026-04-14 19:02
  There is water under the kitchen sink. It drips only when the dishwasher pumps.

turn:leak#1  Kitchen leak  assistant  2026-04-14 19:03
  Then the drain hose of the dishwasher is the likely cause. Check the clamp where it meets the siphon.

turn:leak#2  Kitchen leak  user  2026-04-14 19:04
  The clamp was loose. Dry since an hour ago.
```

`--context` prints one text for a prompt instead of a list: the hits by conversation and day or by document, the oldest
first, with speakers, and with the dates behind words such as `last week`. The budget then includes all of that.

```console
$ memoryd search "What is wrong with the dishwasher?" --kind turn --context
## Kitchen leak, Tuesday, 2026-04-14
user: There is water under the kitchen sink. It drips only when the dishwasher pumps.
assistant: Then the drain hose of the dishwasher is the likely cause. Check the clamp where it meets the siphon.
user: The clamp was loose. Dry since an hour ago.
```

`--recent <N>` adds the most recently updated sources after the hits, whatever they are about. `--recent-collection work`
takes those of the collection `work` first and fills up with others. `--with-metadata` adds to every hit in JSON what was
stored with its source and its turn; it does not count for the budget.

`--also` searches further stores together with that of `--store`, for example a private one and a shared one. The limits
count for the whole result, and every hit names its store.

```console
$ memoryd search "kitchen sink" --also private=private.db --kind turn --context
## Conversation, Tuesday, 2026-04-14 (private)
user: The landlord must not hear about the sink.

## Kitchen leak, Tuesday, 2026-04-14 (main)
user: There is water under the kitchen sink. It drips only when the dishwasher pumps.
assistant: Then the drain hose of the dishwasher is the likely cause. Check the clamp where it meets the siphon.
user: The clamp was loose. Dry since an hour ago.
```

Every store is ranked by its own numbers, as if it were searched alone, and the lists are merged by how well the best
passage of each matches. The order of a store's hits among each other, and their evidence, confidence and similarity, do
not depend on the other stores. How many of them are in the result does, and how much of the text of the last one,
because the limit, the budget and `--recent` count for all stores together. So does the score `fused`, which places the
hits among those of the others. Whoever must not learn anything about a store must not get the result of a search that
includes it.

With `--shared-statistics` they are ranked as if they were one store, and the order then tells how common a word is in
each.

### typeahead

`typeahead on` builds the index for `search --mode typeahead`, a search while somebody types: every word is the start of
one, and all of them have to be there, except for a single letter or digit at the end. The index makes the file up to a
third larger, and storing text takes 1.5 to 3.5 times as long. It is kept up to date by every write; `typeahead off` removes
it.

```console
$ memoryd search "pay ret" --mode typeahead --limit 1 --budget 80
doc:work/retry-policy.md#0  Payment retry policy  2026-03-01 09:00  (cut)
  # Payment retry policy
```

A title that is just what was typed comes first, then other titles, then passages, those with more of the words in full
before the others and newer ones before older ones. A title stands for its source once. `--per-source 1` gives one hit
for each source.

### hints

Attaches words to a passage, a turn or a source by which a search finds it and which are never shown: synonyms, topics,
questions it answers. Somebody has to write them, for example a program that asks a model.

```console
$ memoryd search "plumber"
```

```console
$ echo '{"target": {"item": "turn:leak#0"}, "text": "plumber, water damage"}' | memoryd hints put -
1 hint new or changed
```

```console
$ memoryd search "plumber" --limit 1
turn:leak#0  Kitchen leak  user  2026-04-14 19:02
  There is water under the kitchen sink. It drips only when the dishwasher pumps.
```

The target is `{"item": "<reference>"}` or `{"source": "<id>"}`. An empty text says that there is nothing to add.
`hints pending` lists what has none yet, with `--json` one line for each with its text. `hints show <REF>` prints them.
`hints delete <REF>…` removes them; otherwise they go with the text they are about.

### languages

Every passage is searched in the language it is written in, which its words tell. In ten languages a word is found in
all its forms, and in Danish, Dutch, German, Norwegian and Swedish a compound also by its parts. In others, and where
the language is not clear, words are found as they are written, and long ones with another ending as well.

```console
$ memoryd --store notizen.db add notizen
added      garten.md  1 passage
added      wohnung.md  1 passage
```

```console
$ memoryd --store notizen.db search "Vertrag für die Miete"
doc:wohnung.md#0  Wohnung  2026-03-01 09:00
  # Wohnung

  Der Mietvertrag läuft bis September. Die Kündigungsfrist beträgt drei Monate.
```

```console
$ memoryd --store notizen.db languages show
auto  Automatic
de    German     2 passages
```

`none` stands for passages in another language or in one that is not clear. A passage that tells nothing, such as a
single name, counts as what comes before it in its document or conversation, and else as English.

`set` restricts a store to some languages, for one in which the guess goes wrong. What does not tell its language is
then in the first one. It builds the text index again; text, references, vectors and hints stay. Until it is done a
search finds what it found before, and a write waits, but fails after ten seconds. `languages set auto` goes back, and
`languages set none` does without stemming.

```console
$ memoryd --store notizen.db languages set de en
de  German   2 passages
en  English  0 passages
```

`list` has every language there is. The name can be given instead of the code.

```console
$ memoryd languages list
da  Danish
nl  Dutch
en  English
fr  French
de  German
it  Italian
no  Norwegian
pt  Portuguese
es  Spanish
sv  Swedish
```

### open

Shows an item with its neighbours. The one asked for is marked with `>`.

```console
$ memoryd open turn:leak#1
conversation leak  Kitchen leak  2026-04-14 19:04

turn:leak#0  user  2026-04-14 19:02
  There is water under the kitchen sink. It drips only when the dishwasher pumps.

> turn:leak#1  assistant  2026-04-14 19:03
  Then the drain hose of the dishwasher is the likely cause. Check the clamp where it meets the siphon.

turn:leak#2  user  2026-04-14 19:04
  The clamp was loose. Dry since an hour ago.
```

### show

Prints a whole document as its text, or every turn of a conversation.

```console
$ memoryd show home/bread.md
# Sourdough bread

500 g flour, 350 g water, 100 g starter, 10 g salt. Mix, wait half an hour, fold four times in two hours. Leave it overnight in the fridge and bake for 45 minutes at 240 degrees, the first half with the lid on.

If the loaf is flat, the starter was too cold. Feed the starter every Sunday.
```

```console
$ memoryd show leak
conversation leak  Kitchen leak  2026-04-14 19:04

turn:leak#0  user  2026-04-14 19:02
  There is water under the kitchen sink. It drips only when the dishwasher pumps.

turn:leak#1  assistant  2026-04-14 19:03
  Then the drain hose of the dishwasher is the likely cause. Check the clamp where it meets the siphon.

turn:leak#2  user  2026-04-14 19:04
  The clamp was loose. Dry since an hour ago.
```

Control characters are replaced; `--json` has the exact text. `show <conversation> --key <KEY>` prints the one turn that
`import-chat` stored under this key.

### link

Finds the entities a text names, with the position of each name in characters.

```console
$ memoryd link "Has Mira answered?"
entity:Mira  Mira  "Mira"  4..8
```

### sources

```console
$ memoryd sources --limit 3
leak                       conversation  2026-04-14 19:04  Kitchen leak
work/style-guide.md        document      2026-03-01 09:00  Code style
work/saltmere-machines.md  document      2026-03-01 09:00  Machines in Saltmere
```

### stats

```console
$ memoryd stats
documents      40
conversations  1
turns          3
passages       45
entities       2
facts          3
edges          3
vectors        0
hints          0
languages      english
schema         5
size           196 KiB
```

## Entities

An entity that a fact creates has its id as its name. `put` gives it a name, a kind and other names by which texts and
queries are recognised. If the entity exists, it replaces all of these and the attributes.

```console
$ memoryd entity put person:tess --name Tess --kind person --alias "Tess Marrow" --attrs '{"desk": 4}'
entity:person:tess  Tess  person  also Tess Marrow
  attributes: {"desk":4}
```

```console
$ memoryd link "Tess Marrow approved it."
entity:person:tess  Tess  "Tess Marrow"  0..11
```

```console
$ memoryd entity list
entity:Heron        Heron
entity:Mira         Mira
entity:person:tess  Tess   person  also Tess Marrow
```

```console
$ memoryd entity find mi
entity:Mira  Mira
```

```console
$ memoryd entity get Mira
entity:Mira  Mira
```

`neighbors` lists the facts that hold, the strongest first. `--at` asks for another time, `--relation` for one relation.

```console
$ memoryd entity neighbors Mira
entity:Mira  lives_in  Quillhaven    since 2026-02-01  seen once  weight 1.00
entity:Mira  works_on  entity:Heron  since 2026-12-24  seen once  weight 1.00
```

```console
$ memoryd entity neighbors Mira --at 2025-01-01
entity:Mira  lives_in  Port Ellery  2024-05-01 to 2026-02-01  seen once  weight 1.00
```

`history` shows every state of a relation, and below it when and where each was observed.

```console
$ memoryd entity history Mira lives_in
entity:Mira  lives_in  Port Ellery  2024-05-01 to 2026-02-01  seen once  weight 1.00
  2024-05-01 00:00  no source

entity:Mira  lives_in  Quillhaven  since 2026-02-01  seen once  weight 1.00
  2026-02-01 00:00  turn:leak#0
```

`merge` declares the second entity to be the first; `unmerge` takes it back.

```console
$ memoryd observe --subject "M. Tolland" --relation likes --value tea
1 fact stored
new entities: M. Tolland
```

```console
$ memoryd entity merge Mira "M. Tolland"
entity:Mira  Mira  also M. Tolland
  merged: M. Tolland
```

```console
$ memoryd entity unmerge "M. Tolland"
entity:M. Tolland  M. Tolland
```

`delete` removes an entity and every fact about it. Text that names it stays.

```console
$ memoryd entity delete "M. Tolland"
deleted 1 fact, 1 entity
```

## Moving and deleting

### export

Writes the whole store as JSON Lines to stdout or to a new file. An existing file is not overwritten. On
Unix only the owner can read the new file; on Windows it has the permissions of its folder.

```console
$ memoryd export backup.jsonl
documents      40
conversations  1
turns          3
passages       45
entities       3
facts          3
edges          3
vectors        0
hints          0
languages      english
schema         5
size           196 KiB
```

### import

Creates a store from an export, from a file or from stdin with `-`. References stay the same. The store must be new or
empty, and nothing is stored when the export is damaged or incomplete.

```console
$ memoryd --store copy.db import backup.jsonl
documents      40
conversations  1
turns          3
passages       45
entities       3
facts          3
edges          3
vectors        0
hints          0
languages      english
schema         5
size           196 KiB
```

### backup

Copies the store to a new file while others use it. The copy is a store like any other. Copying the file itself can miss
the last writes while a server is running.

```console
$ memoryd backup copy-of-today.db
documents      40
conversations  1
turns          3
passages       45
entities       3
facts          3
edges          3
vectors        0
hints          0
languages      english
schema         5
size           196 KiB
```

### delete

Deletes a document or conversation with every fact found in it. The text is overwritten in the file. `--turn
<REF>` deletes a single turn instead, such as `--turn turn:leak#1`; the others keep their references.

```console
$ memoryd delete leak
deleted 3 turns, 1 fact
```

### purge

The text of a deletion can stay in the log of the store while another process is reading; `delete` says so then, and
`"purged"` is `false` in JSON. `purge` empties the log. It fails when a reader does not finish within ten seconds.

```console
$ memoryd purge
deleted text is in none of the store's files
```

## Search by meaning

A question that shares no word with the stored text finds nothing by words. A build with the feature `models` can also
search by meaning, and let a model put the best hits into a better order. The models run on this machine.

```sh
cargo install --locked --git https://github.com/nicolaswehmeyer/memoryd memoryd-cli --features models
```

`models download` is the only decision. Without a name it gets `compact`, 164 MB, which knows a hundred languages. From
then on every store that a command creates has vectors. A store without any gets them with the next text if it has fewer
than 2,000 passages; `embed` does it for a larger one, and the MCP server for any, in the background. `--words-only`, or
the variable `MEMORYD_WORDS_ONLY`, leaves a store without vectors as it is.

The default build has neither these commands nor any network code. In a build with the feature, `models download` is the
only command that uses the network: it gets the files over HTTPS from huggingface.co and the hosts it redirects to, each
at a fixed revision, and compares their checksums. Nothing of a store is sent. A proxy in the environment is used.
Everything else works offline, and a command that needs a missing model says so and downloads nothing.

```console
$ memoryd models list
english       35 MB   BAAI/bge-small-en-v1.5, converted by Xenova, MIT                      not downloaded
multilingual  135 MB  intfloat/multilingual-e5-small, converted by Xenova, MIT              not downloaded
compact       164 MB  hotchpotch/bekko-embedding-v1-a8m, MIT                                not downloaded
static        57 MB   hotchpotch/bekko-static-embedding-v1, MIT                             not downloaded
reranker      24 MB   cross-encoder/ms-marco-MiniLM-L6-v2, converted by Xenova, Apache-2.0  not downloaded
```

For other languages than English there are three. `compact` is the one to choose for a new store: it finds nearly as
much as `multilingual`, and on macOS and with musl it needs a good half of its memory. `static` needs less than a fifth
of the memory of `multilingual`, is many times faster, and finds less. `english` is never used unasked.
[decisions.md](decisions.md#models-of-the-command-line-tool) compares them. The MCP server lets go of a model that
nobody has needed for five minutes, or for as long as `mcp --model-idle` says, and its memory goes back to the system.
The models are kept in the cache folder of the user, or in the folder that `--models` or `MEMORYD_MODELS` names.

```console
$ memoryd models download english
english  35 MB  BAAI/bge-small-en-v1.5, converted by Xenova, MIT  models/english
```

`embed` gives every passage of a store a vector. From then on every command that stores text, and the MCP server, do it
for what is new, and every search looks for both words and meaning. Here with the notes of the corpus in a new store,
and a strict search:

```console
$ memoryd search "paying again when the card was declined" --limit 1 --mode inject
```

```console
$ memoryd embed --model english
42 passages embedded with bge-small-en-v1.5@int8-ea104dac
```

```console
$ memoryd search "paying again when the card was declined" --limit 1 --mode inject
doc:work/retry-policy.md#0  Payment retry policy  2026-03-01 09:00
  # Payment retry policy

  Failed card charges are retried three times: after one minute, after ten minutes and after two hours. A decline with the code `DO_NOT_HONOR` is never retried, because the bank will not change its mind.

  The delay lives in `charge_backoff` in `billing/config.toml`. Raising the number of attempts above three needs a word with Tess first, since the processor charges us per attempt.
```

With `--embed-hints`, or the variable `MEMORYD_EMBED_HINTS`, the hints of a passage are part of the text that gets the
vector. Every program that writes to the store has to do it alike. What it brings is in
[decisions.md](decisions.md#hints-are-a-column-of-the-index-and-never-part-of-a-result).

`embed --model multilingual --replace` changes the model. On a machine without the model of a store, its text is
searched by words and new text gets no vectors, with a warning; `embed` catches up later.

`search --rerank` and `mcp --rerank` let the model `reranker` read the first fifty passages together with the question.
It is made for English, finds the answer in first place more often, and takes one to four tenths of a second longer;
[decisions.md](decisions.md#a-reranker-is-a-hook-and-an-option) has the numbers.

## mcp

`memoryd mcp` serves the store to an MCP client. See [mcp.md](mcp.md).

## JSON output

The shapes are the types of the library, whose documentation describes every field. Fields without a value are `null`.

| Command | Output | Type |
|:--|:--|:--|
| `add` | one line per file | `Stored` |
| `import-chat` | one line per conversation | `Stored` |
| `search` | one line per hit | `Hit` |
| `search --context` | one document | `Context` |
| `open` | one document | `Item` |
| `show` | one document, or one line per turn; one document with `--key` | `Document` or `StoredTurn` |
| `observe` | one document | `Observed` |
| `relation declare`, `relation list` | one line per relation | `RelationSpec` |
| `entity put`, `entity get`, `entity merge`, `entity unmerge` | one document | `EntityInfo` |
| `entity find`, `entity list` | one line per entity | `EntityInfo` |
| `entity neighbors` | one line per fact | `Edge` |
| `entity history` | one line per state | `HistoryEntry` |
| `entity delete`, `delete`, `hints delete` | one document | `Deleted` |
| `link` | one line per mention | `Mention` |
| `hints put` | one document | `{"changed"}` |
| `hints pending` | one line per item | `PendingHint` |
| `hints show` | one document | `{"text"}` |
| `languages` | one line per language | `{"code", "name", "passages"}` |
| `sources` | one line per source | `SourceInfo` |
| `purge` | one document | `{"purged": true}` |
| `stats`, `import`, `backup`, `export <FILE>`, `typeahead` | one document | `Stats` |
| `embed` | one document | `{"model", "embedded"}` |
| `models list`, `models download` | one line per model | `{"name", "origin", "bytes", "downloaded", "folder"}` |

`export` without a file always prints the export itself. One example of each type:

```console
$ memoryd --json add notes/work/pricing.md
{"source":"pricing.md","created":true,"references":["doc:pricing.md#3"],"added":1,"changed":0,"unchanged":0,"removed":0,"observations_removed":0,"metadata_changed":false,"redacted":0}
```

```console
$ memoryd --json search "price of a seat" --limit 1 --budget 60 --kind document
{"reference":"doc:work/pricing.md#0","merged":[],"kind":"document","source":"work/pricing.md","title":"Pricing","heading":"Pricing","collection":null,"time":"2026-03-01T09:00:00.000Z","role":null,"author":null,"text":"# Pricing\n\nA seat costs 29 crowns a month.","truncated":true,"channels":["lexical"],"scores":{"fused":1.05,"evidence":1.0,"similarity":null,"confidence":0.5,"reranked":null}}
```

```console
$ memoryd --json open doc:work/pricing.md#0
{"kind":"document","source":{"id":"work/pricing.md","kind":"document","title":"Pricing","collection":null,"created":"2026-03-01T09:00:00.000Z","updated":"2026-03-01T09:00:00.000Z","metadata":null},"passage":{"reference":"doc:work/pricing.md#0","heading":"Pricing","text":"# Pricing\n\nA seat costs 29 crowns a month. Harbours with more than a hundred seats get a fifth off. Museums and rescue stations use Heron for free; ask Mira before promising that to anybody else.\n\nWe tried a price per ship in the spring and gave it up. Customers could not predict their bill.\n"},"before":null,"after":null}
```

```console
$ memoryd --json show work/pricing.md
{"id":"work/pricing.md","title":"Pricing","text":"# Pricing\n\nA seat costs 29 crowns a month. Harbours with more than a hundred seats get a fifth off. Museums and rescue stations use Heron for free; ask Mira before promising that to anybody else.\n\nWe tried a price per ship in the spring and gave it up. Customers could not predict their bill.\n","collection":null,"time":"2026-03-01T09:00:00.000Z","metadata":null}
```

```console
$ memoryd --json open entity:Mira
{"kind":"entity","entity":{"id":"Mira","kind":null,"name":"Mira","aliases":[],"attrs":null,"merged":[]},"edges":[{"subject":"Mira","subject_name":"Mira","relation":"lives_in","object":{"value":"Port Ellery"},"object_name":null,"count":1,"weight":1.0,"valid_from":"2024-05-01T00:00:00.000Z","last_seen":"2024-05-01T00:00:00.000Z","valid_to":null},{"subject":"Mira","subject_name":"Mira","relation":"works_on","object":{"entity":"Heron"},"object_name":"Heron","count":1,"weight":0.9999999945270913,"valid_from":"2026-12-24T17:13:32.888Z","last_seen":"2026-12-24T17:13:32.888Z","valid_to":null}]}
```

```console
$ memoryd --json observe --subject Mira --relation met --entity Tess --at 2026-03-02
{"added":1,"unchanged":0,"entities_created":["Tess"],"redacted":0}
```

```console
$ memoryd --json relation list
{"name":"lives_in","kind":"state","half_life_days":null}
{"name":"met","kind":"event","half_life_days":90.0}
```

```console
$ memoryd --json entity get Mira
{"id":"Mira","kind":null,"name":"Mira","aliases":[],"attrs":null,"merged":[]}
```

```console
$ memoryd --json entity neighbors Mira --relation met --at 2026-03-02
{"subject":"Mira","subject_name":"Mira","relation":"met","object":{"entity":"Tess"},"object_name":"Tess","count":1,"weight":1.0,"valid_from":"2026-03-02T00:00:00.000Z","last_seen":"2026-03-02T00:00:00.000Z","valid_to":null}
```

```console
$ memoryd --json entity history Mira met
{"edge":{"subject":"Mira","subject_name":"Mira","relation":"met","object":{"entity":"Tess"},"object_name":"Tess","count":1,"weight":0.10097185075605594,"valid_from":"2026-03-02T00:00:00.000Z","last_seen":"2026-03-02T00:00:00.000Z","valid_to":null},"observations":[{"subject":"Mira","relation":"met","object":{"entity":"Tess"},"at":"2026-03-02T00:00:00.000Z","weight":1.0,"source":null}]}
```

```console
$ memoryd --json link "Mira"
{"entity":"Mira","name":"Mira","text":"Mira","start":0,"end":4}
```

```console
$ memoryd --json sources --limit 1
{"id":"pricing.md","kind":"document","title":"Pricing","collection":null,"created":"2026-03-01T09:00:00.000Z","updated":"2026-03-01T09:00:00.000Z","metadata":null}
```

```console
$ memoryd --json stats
{"documents":41,"conversations":0,"turns":0,"passages":43,"entities":4,"observations":3,"edges":3,"vectors":0,"hints":0,"vector_model":null,"vector_dimension":null,"vector_min_similarity":null,"languages":["en"],"typeahead":false,"passage_sizes":{"tail":200,"target_min":400,"target_max":900,"max":1300},"schema_version":5,"file_bytes":204800}
```

```console
$ memoryd --json delete pricing.md
{"passages":1,"turns":0,"vectors":0,"hints":0,"observations":0,"entities":0,"purged":true}
```

`open` returns `{"kind": "document", "source", "passage", "before", "after"}`,
`{"kind": "turn", "source", "turn", "before", "after"}` or `{"kind": "entity", "entity", "edges"}`.
