# memoryd-cli

The command `memoryd`: long-term memory for AI agents in one local file, on the command line and as an MCP memory
server. It is a front end of the library [memoryd](https://github.com/nicolaswehmeyer/memoryd).

```sh
cargo install --locked --git https://github.com/nicolaswehmeyer/memoryd memoryd-cli
```

Building it needs Rust 1.89 or later and a C compiler.

```console
$ echo '{"conversation": "standup-12", "role": "user", "author": "Mira", "text": "I moved to Quillhaven last week.", "time": "2026-03-04T09:00:00Z"}' | memoryd import-chat -
added      standup-12  1 turn

$ memoryd search "When did Mira move?" --context
## Conversation, Wednesday, 2026-03-04
Mira: I moved to Quillhaven last week [2026-02-23 to 2026-03-03].
```

`memoryd add <paths>` stores Markdown and text files, `memoryd observe` states facts for the knowledge graph, and
`memoryd delete <source>` deletes a source with the facts found in it. The store is `./memory.db` unless `--store` or
`MEMORYD_STORE` names another file. Text in another language than English needs `--languages`, such as `--languages de`,
with the command that creates the store, or `memoryd languages set de` later.

By default it searches by words and has no network code. With `--features models` it can download small models once, by
an explicit command, and then also search by meaning on your machine, see [Search by
meaning](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/cli.md#search-by-meaning).

As an MCP server for Claude Code:

```sh
claude mcp add --scope user --transport stdio memoryd -- memoryd --store /absolute/path/memory.db mcp
```

With `--languages de` at the end the server creates a store for German.

- [All commands](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/cli.md)
- [The MCP server and other clients](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/mcp.md)
- [Use cases](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/use-cases.md)

Licensed under MIT or Apache-2.0, at your option.
