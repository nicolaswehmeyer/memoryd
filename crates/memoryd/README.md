# memoryd

Long-term memory for AI agents in one local file: documents, conversations and a temporal knowledge graph, searched
together. Text is stored word for word, apart from keys and tokens, which are replaced. Nothing calls a language model,
and the crate has no network code.

```rust,no_run
use memoryd::{Document, Options, Query, Store, Timestamp, Turn};

fn main() -> memoryd::Result<()> {
    let store = Store::open("memory.db", Options::default())?;
    store.put_document(&Document::new(
        "notes/retries.md",
        "# Retries\n\nPayments are retried three times with a growing delay.",
    ))?;
    let turn = Turn::new("user", "I moved to Quillhaven last week.").author("Mira");
    store.put_turns("standup-12", &[turn.time(Timestamp::now())])?;

    // Hits with references and scores, best first.
    for hit in store.search(Query::new("how often do we retry payments?").budget(1200))? {
        println!("{} {}", hit.reference, hit.text);
    }
    // One text for a prompt, by conversation and day, with the dates that "last week" means.
    println!("{}", store.context("When did Mira move?")?.text);
    store.close()
}
```

A search matches words. With vectors it also finds what shares no word with the question: pass them as numbers, or a
model behind the trait `Embedder`; `Reranker` is the hook for a second model that orders the best hits. The crate
contains no model. It bundles SQLite, so building it needs a C compiler, and Rust 1.89 or later.

The default threshold is lenient: one matching word can be enough, and with vectors a search returns the nearest
passages to every question. See the [limitations](https://github.com/nicolaswehmeyer/memoryd#limitations) for
measurements.

Within one process, use the file of an open store only through this library: a second copy of SQLite can corrupt it. The
documentation of the crate says more about this, about compatibility and about what is still experimental.

- [Project and measurements](https://github.com/nicolaswehmeyer/memoryd#readme)
- [Comparison with other memory systems](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/comparison.md)
- [Design](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/design.md)
- [Command line tool and MCP server](https://github.com/nicolaswehmeyer/memoryd/tree/main/crates/memoryd-cli)

Licensed under MIT or Apache-2.0, at your option.
