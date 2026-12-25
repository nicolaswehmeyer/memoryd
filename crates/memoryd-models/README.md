# memoryd-models

Small models for search by meaning that run on the CPU of the same machine: four that turn text into vectors, and one that
says how well a passage answers a question. Made for [memoryd](https://github.com/nicolaswehmeyer/memoryd), and usable
without it.

```rust,no_run
use std::sync::Arc;

use memoryd::{EmbeddingWorker, Options, Query, Store, WorkerOptions};
use memoryd_models::{LocalEmbedder, Model, ModelFolder, Settings};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = ModelFolder::of_user()?;
    folder.download(Model::Compact)?; // once; nothing else uses the network

    let store = Arc::new(Store::open("memory.db", Options::default())?);
    let embedder = Arc::new(LocalEmbedder::new(&folder, Model::Compact, Settings::default())?);
    // Gives everything that is stored a vector, without holding up who stores it.
    let _worker = EmbeddingWorker::start(store.clone(), embedder.clone(), WorkerOptions::default());

    let question = "Where does the ferry land?";
    let hits = store.search(Query::new(question).vector(embedder.embed_query(question)?))?;
    println!("{hits:?}");
    Ok(())
}
```

| Model | Languages | Download | Memory | Short passages per second | A question |
|---|---|---:|---:|---:|---:|
| `English` | English | 35 MB | 89 MB | 394 | 1.7 ms |
| `Multilingual` | about 100 | 136 MB | 479 MB | 606 | 1.4 ms |
| `Compact` | about 100 | 165 MB | 332 MB | 612 | 0.8 ms |
| `Static` | 40 | 58 MB | 87 MB | 35,382 | 0.06 ms |

Measured with four threads on an Apple M5 Ultra with passages of about 45 words; the memory is that of a process that does
nothing else. `docs/decisions.md` in the repository compares what they find.

- **For a desktop application:** `Compact`, or `Static` where memory is scarce, with `Settings::default()`: at most four
  threads, and the model goes after five idle minutes. The system may count its memory as part of the process until it
  needs it for something else.
- **For a server:** `Compact` with `Settings::dedicated()`: up to 16 threads, and the model stays. For English alone `English`.

The features `download` and `memoryd` are on by default. Without the first there is no network code, without the second no
part of the library. Needs Rust 1.89 and a C compiler, the latter for the encryption of the download.

Licensed under MIT or Apache-2.0. The models have licences of their own, see `Model::origin`.
