# memoryd-models

Small models for search by meaning that run on the CPU of the same machine: four that turn text into vectors, and one
that says how well a passage answers a question. Made for [memoryd](https://github.com/nicolaswehmeyer/memoryd), and
usable without it.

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

| Model | Languages | Download | Memory | after letting go | Short passages per second | A question |
|---|---|---:|---:|---:|---:|---:|
| `English` | English | 35 MB | 71 MiB | 15 MiB | 391 | 2.44 ms |
| `Multilingual` | about 100 | 135 MB | 443 MiB | 91 MiB | 406 | 1.84 ms |
| `Compact` | about 100 | 164 MB | 252 MiB | 48 MiB | 480 | 0.84 ms |
| `Static` | 40 | 57 MB | 79 MiB | 14 MiB | 29,767 | 0.06 ms |

Measured with four threads on an Apple M5 Ultra with passages of about 45 words, in a process that does nothing else and
uses the `ReleasingAllocator`. The memory after letting go is the most in 50 rounds. On Linux with musl everything takes
a little longer and `Static` several times as long. `docs/decisions.md` in the repository compares what the models find.

- **For a desktop application:** `Compact`, or `Static` where memory is scarce, with `Settings::default()`: at most four
  threads, and the model goes after five idle minutes.
- **For a server:** `Compact` with `Settings::dedicated()`: up to 16 threads, and the model stays. For English alone
  `English`.

## Memory

A model that was let go is freed, but most allocators keep blocks of this size for later. That of macOS keeps them all,
and a process that loads a model again and again grows to several times its size. What a library allocates is up to the
program, so say in your program that large blocks go back to the system when they are freed:

```rust
#[global_allocator]
static ALLOCATOR: memoryd_models::ReleasingAllocator = memoryd_models::ReleasingAllocator;
```

This holds for the whole program. On Unix every block of 64 KiB or more is a memory mapping of its own: asking for one
and freeing it are calls into the kernel, growing it copies it, and Linux allows a process about 65,000 mappings
(`vm.max_map_count`). Smaller blocks and everything on Windows stay with the allocator of the system.

The features `download` and `memoryd` are on by default. Without the first there is no network code, without the second
no part of the library. Needs Rust 1.89 and a C compiler, the latter for the encryption of the download.

Licensed under MIT or Apache-2.0. The models have licences of their own, see `Model::origin`.
