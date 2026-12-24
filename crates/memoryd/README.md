# memoryd

Long-term memory for AI agents in one SQLite file: documents, conversations and a temporal knowledge graph, searched
together. Text is stored verbatim, nothing calls a model or the network, and a search returns nothing when nothing is good
enough.

```rust,no_run
use memoryd::{Document, Options, Query, Store, Turn};

fn main() -> memoryd::Result<()> {
    let store = Store::open("memory.db", Options::default())?;
    store.put_document(&Document::new(
        "notes/retries.md",
        "# Retries\n\nPayments are retried three times with a growing delay.",
    ))?;
    store.put_turns("standup-12", &[Turn::new("user", "The invoice export is slow again.")])?;

    for hit in store.search(&Query::new("how often do we retry payments?").budget(1200))? {
        println!("{} {}", hit.reference, hit.text);
    }
    store.close()
}
```

Within one process, use the file of an open store only through this library: a second copy of SQLite can corrupt it. The
documentation of the crate says more about this, about compatibility and about what is still experimental.

Licensed under MIT or Apache-2.0, at your option.
