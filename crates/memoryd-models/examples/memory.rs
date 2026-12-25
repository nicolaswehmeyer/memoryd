//! What a model costs: `memory <folder with the models> <model> <cycles>` loads it, uses it and lets it go again and
//! again, and prints the footprint of the process in MiB and the times as one line of JSON.
//!
//! With the allocator of the system. `memory_released` does the same with that of this crate.

#[path = "../tests/common/mod.rs"]
mod common;

use std::thread;
use std::time::{Duration, Instant};

use common::footprint;
use memoryd_models::{LocalEmbedder, LocalReranker, Model, ModelFolder, Settings};

const QUESTION: &str = "Wann fährt der Zug nach Hafenstadt?";

enum Local {
    Embedder(LocalEmbedder),
    Reranker(LocalReranker),
}

impl Local {
    fn passages(&self, texts: &[String]) {
        match self {
            Self::Embedder(model) => drop(model.embed_passages(texts).unwrap()),
            Self::Reranker(model) => drop(model.score(QUESTION, texts).unwrap()),
        }
    }

    fn question(&self) {
        match self {
            Self::Embedder(model) => drop(model.embed_query(QUESTION).unwrap()),
            Self::Reranker(model) => drop(model.score(QUESTION, &["Um acht.".to_owned()]).unwrap()),
        }
    }

    fn unload(&self) {
        match self {
            Self::Embedder(model) => model.unload(),
            Self::Reranker(model) => model.unload(),
        }
    }
}

fn milliseconds(work: impl FnOnce()) -> f64 {
    let start = Instant::now();
    work();
    (start.elapsed().as_secs_f64() * 100_000.0).round() / 100.0
}

#[allow(clippy::print_stdout)]
pub fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [program, folder, model, cycles] = &arguments[..] else {
        panic!("memory <folder> <model> <cycles>");
    };
    let folder = ModelFolder::new(folder);
    let model = Model::from_name(model).unwrap();
    let cycles: usize = cycles.parse().unwrap();
    let texts: Vec<String> = (0..64)
        .map(|n| {
            format!(
                "Der Zug nach Hafenstadt fährt um {n} Uhr von Gleis drei, und wir treffen uns vorher am Kiosk. The \
                 harbour fair starts on Saturday at ten. Bring the tent and the rope, and tell Olin that the ferry \
                 leaves an hour later than last year."
            )
        })
        .collect();
    let settings = Settings::default().threads(4).idle(None);
    let local = match model.recipe() {
        Some(_) => Local::Embedder(LocalEmbedder::new(&folder, model, settings).unwrap()),
        None => Local::Reranker(LocalReranker::new(&folder, model, settings).unwrap()),
    };

    let before = footprint();
    let first_call = milliseconds(|| local.passages(&texts[..1]));
    let batch = milliseconds(|| local.passages(&texts));
    let mut questions: Vec<f64> = (0..101)
        .map(|_| milliseconds(|| local.question()))
        .collect();
    questions.sort_by(f64::total_cmp);
    let (mut loaded, mut unloaded) = (Vec::new(), Vec::new());
    for _ in 0..cycles {
        local.passages(&texts);
        loaded.push(footprint());
        local.unload();
        thread::sleep(Duration::from_millis(200));
        unloaded.push(footprint());
    }
    let most = |of: &[f64]| of.iter().copied().fold(0.0, f64::max).round();
    let result = serde_json::json!({
        "allocator": if program.contains("memory_released") { "releasing" } else { "system" },
        "system": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "libc": if cfg!(target_env = "musl") { "musl" } else if cfg!(target_env = "gnu") { "glibc" } else { "" },
        "model": model.name(),
        "cycles": cycles,
        "footprint_mib": {
            "before": before.round(),
            "loaded_first": loaded[0].round(),
            "loaded_most": most(&loaded),
            "unloaded_first": unloaded[0].round(),
            "unloaded_last": unloaded[cycles - 1].round(),
            "unloaded_most": most(&unloaded),
        },
        "first_call_ms": first_call,
        "question_ms": questions[50],
        "passages_per_second": (64_000.0 / batch).round(),
    });
    println!("{result}");
}
