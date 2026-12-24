# memoryd

Long-term memory for AI agents in one local file: documents, conversations and a temporal knowledge graph, searched
together with FTS5 full-text search. Text is stored verbatim, nothing calls a model, and the crate has no network code.
A search returns nothing when no item contains enough of the query's words. The default threshold is lenient: one
matching word can be enough, and with vectors a search returns the nearest passages, see the [weak spots](https://github.com/nicolaswehmeyer/memoryd#where-it-is-weak).

```rust,no_run
use memoryd::{Document, Options, Query, Store, Turn};

fn main() -> memoryd::Result<()> {
    let store = Store::open("memory.db", Options::default())?;
    store.put_document(&Document::new(
        "notes/retries.md",
        "# Retries\n\nPayments are retried three times with a growing delay.",
    ))?;
    store.put_turns("standup-12", &[Turn::new("user", "The invoice export is slow again.")])?;

    for hit in store.search(Query::new("how often do we retry payments?").budget(1200))? {
        println!("{} {}", hit.reference, hit.text);
    }
    store.close()
}
```

Vectors are optional and come from the caller, as numbers or from a model behind the trait `Embedder`. With them a search
also finds what shares no word with the question. The crate bundles SQLite, so building it needs a C compiler, and Rust
1.89 or later.

Within one process, use the file of an open store only through this library: a second copy of SQLite can corrupt it. The
documentation of the crate says more about this, about compatibility and about what is still experimental.

- [Project and measurements](https://github.com/nicolaswehmeyer/memoryd#readme), with the weak spots
- [Design](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/design.md)
- [Benchmarks](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/benchmarks.md)
- [Command line tool and MCP server](https://github.com/nicolaswehmeyer/memoryd/tree/main/crates/memoryd-cli)

Licensed under MIT or Apache-2.0, at your option.
