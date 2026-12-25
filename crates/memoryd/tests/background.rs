//! Vectors that are made in the background.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use common::{day, store, turn};
use memoryd::{
    Embedder, EmbeddingWorker, Error, Hint, ModelError, Options, Origin, Query, Store,
    WorkerOptions,
};

const PATIENCE: Duration = Duration::from_secs(60);

/// Knows one word, and can be slow or broken.
#[derive(Default)]
struct Toy {
    slow: Duration,
    is_broken: AtomicBool,
    calls: AtomicUsize,
    seen: Mutex<Vec<String>>,
}

impl Embedder for Toy {
    fn model(&self) -> &str {
        "toy"
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        thread::sleep(self.slow);
        if self.is_broken.load(Ordering::Relaxed) {
            return Err("broken".into());
        }
        self.seen.lock().unwrap().extend(texts.iter().cloned());
        texts.iter().map(|text| self.embed_query(text)).collect()
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, ModelError> {
        Ok(vec![1.0, text.matches("boat").count() as f32])
    }

    fn min_similarity(&self) -> Option<f64> {
        Some(0.9)
    }
}

fn quick() -> WorkerOptions {
    WorkerOptions::default()
        .delay(Duration::from_millis(1))
        .interval(Duration::from_millis(20))
}

fn started(
    toy: Toy,
    options: WorkerOptions,
) -> (Arc<Store>, Arc<Toy>, EmbeddingWorker, tempfile::TempDir) {
    let (store, directory) = store().into_parts();
    let (store, toy) = (Arc::new(store), Arc::new(toy));
    let worker = EmbeddingWorker::start(Arc::clone(&store), Arc::<Toy>::clone(&toy), options);
    (store, toy, worker, directory)
}

struct Panicking;

impl Embedder for Panicking {
    fn model(&self) -> &str {
        "panicking"
    }

    fn embed_passages(&self, _: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        panic!("a bug in a model");
    }

    fn embed_query(&self, _: &str) -> Result<Vec<f32>, ModelError> {
        Ok(vec![1.0])
    }
}

/// The store stays usable, and the status says why there are no vectors.
#[test]
fn a_panic_of_the_model_is_reported() {
    let (store, _directory) = store().into_parts();
    let store = Arc::new(store);
    let worker = EmbeddingWorker::start(Arc::clone(&store), Arc::new(Panicking), quick());
    let said = [turn("user", day(1), "The boat is red.")];
    store.put_turns("a", &said).unwrap();
    assert!(!worker.wait_until_idle(PATIENCE));
    let status = worker.status();
    assert!(status.last_error.unwrap().contains("panicked"));
    assert!(!status.is_idle);
    assert_eq!(store.search("boat").unwrap().len(), 1);
}

#[test]
fn a_write_does_not_wait_and_the_text_is_found_meanwhile() {
    let toy = Toy {
        slow: Duration::from_millis(400),
        ..Toy::default()
    };
    let (store, _, worker, _directory) = started(toy, quick());
    let start = Instant::now();
    store
        .put_turns("a", &[turn("user", day(1), "The boat is red.")])
        .unwrap();
    assert!(start.elapsed() < Duration::from_millis(300));
    assert_eq!(store.search("boat").unwrap().len(), 1);
    assert!(worker.wait_until_idle(PATIENCE));
    let stats = store.stats().unwrap();
    assert_eq!((stats.vectors, stats.vector_min_similarity), (1, Some(0.9)));
    let hits = store
        .search(Query::new("vessel").vector(vec![1.0, 1.0]))
        .unwrap();
    assert_eq!(hits.len(), 1);
    // It may have seen the write before the store had counted it, and then looks once more.
    while !worker.status().is_idle {
        assert!(start.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(1));
    }
    let status = worker.status();
    assert_eq!((status.embedded, status.last_error), (1, None));
}

#[test]
fn writes_from_everywhere_are_noticed() {
    let (store, _, worker, directory) = started(Toy::default(), quick());
    thread::scope(|scope| {
        for writer in 0..4 {
            let store = &store;
            scope.spawn(move || {
                for n in 0..20 {
                    let text = format!("Boat {writer} number {n}.");
                    store
                        .put_turns(format!("c{writer}"), &[turn("user", day(1), &text)])
                        .unwrap();
                }
            });
        }
    });
    assert!(worker.wait_until_idle(PATIENCE));
    assert_eq!(store.stats().unwrap().vectors, 80);

    // As another process would: the file is opened a second time.
    let other = Store::open(common::store_path(directory.path()), Options::default()).unwrap();
    other
        .put_turns("other", &[turn("user", day(1), "One more boat.")])
        .unwrap();
    let start = Instant::now();
    while store.stats().unwrap().vectors < 81 {
        assert!(start.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_model_that_fails_is_tried_again() {
    let toy = Toy {
        is_broken: true.into(),
        ..Toy::default()
    };
    let (store, toy, worker, _directory) = started(toy, quick());
    store
        .put_turns("a", &[turn("user", day(1), "The boat is red.")])
        .unwrap();
    assert!(!worker.wait_until_idle(Duration::from_millis(100)));
    assert!(worker.status().last_error.unwrap().contains("broken"));
    toy.is_broken.store(false, Ordering::Relaxed);
    assert!(worker.wait_until_idle(PATIENCE));
    assert_eq!(worker.status().last_error, None);
}

#[test]
fn it_ends_with_the_store_and_at_once_when_it_is_stopped() {
    let slowly = WorkerOptions::default().interval(Duration::from_secs(3600));
    let (store, toy, worker, _directory) = started(Toy::default(), slowly.clone());
    assert!(worker.wait_until_idle(PATIENCE));
    let start = Instant::now();
    assert_eq!(worker.stop().embedded, 0);
    assert!(start.elapsed() < PATIENCE);
    assert_eq!(worker.stop(), worker.status());
    store
        .put_turns("a", &[turn("user", day(1), "The boat is red.")])
        .unwrap();
    assert_eq!(toy.calls.load(Ordering::Relaxed), 0);

    let worker = EmbeddingWorker::start(Arc::clone(&store), toy, slowly);
    assert!(worker.wait_until_idle(PATIENCE));
    store.close().unwrap();
    assert!(!worker.wait_until_idle(Duration::from_millis(50)) || worker.status().is_idle);
    assert!(matches!(store.stats(), Err(Error::Closed)));
    drop(worker);
}

/// What changes while the model reads it is embedded again, so no vector stands for text that is gone.
#[test]
fn a_change_during_the_model_is_not_lost() {
    let directory = tempfile::tempdir().unwrap();
    let options = Options::default().embed_hints(true);
    let store = Arc::new(Store::open(common::store_path(directory.path()), options).unwrap());
    let toy = Arc::new(Toy {
        slow: Duration::from_millis(100),
        ..Toy::default()
    });
    let stored = store
        .put_turns("a", &[turn("user", day(1), "It is red.").key("k")])
        .unwrap();
    let worker = EmbeddingWorker::start(Arc::clone(&store), Arc::<Toy>::clone(&toy), quick());
    while toy.calls.load(Ordering::Relaxed) == 0 {
        thread::yield_now();
    }
    let target = Origin::Item(stored.references[0].clone());
    store.put_hints(&[Hint::new(target, "boat")]).unwrap();
    assert!(worker.wait_until_idle(PATIENCE));
    assert_eq!(toy.seen.lock().unwrap().last().unwrap(), "It is red.\nboat");
    let hits = store
        .search(Query::new("x").vector(vec![1.0, 1.0]))
        .unwrap();
    assert!(hits[0].scores.similarity.unwrap() > 0.99);
}

#[test]
fn a_stop_ends_the_wait_of_another_thread() {
    let toy = Toy {
        is_broken: true.into(),
        ..Toy::default()
    };
    let forever = WorkerOptions::default().interval(Duration::MAX);
    let (store, toy, worker, _directory) = started(toy, forever);
    store
        .put_turns("a", &[turn("user", day(1), "The boat is red.")])
        .unwrap();
    while toy.calls.load(Ordering::Relaxed) == 0 {
        store
            .put_turns("b", &[turn("user", day(1), "Again.")])
            .unwrap();
        thread::sleep(Duration::from_millis(5));
    }
    thread::scope(|scope| {
        let waiting = scope.spawn(|| worker.wait_until_idle(Duration::MAX));
        thread::sleep(Duration::from_millis(20));
        worker.stop();
        assert!(!waiting.join().unwrap());
    });
}

#[test]
fn a_worker_that_was_stopped_midway_is_not_done() {
    let toy = Toy {
        slow: Duration::from_millis(50),
        ..Toy::default()
    };
    let (store, directory) = store().into_parts();
    let store = Arc::new(store);
    let turns: Vec<_> = (0..40)
        .map(|n| turn("user", day(1), &format!("Boat {n}.")))
        .collect();
    store.put_turns("a", &turns).unwrap();
    let toy = Arc::new(toy);
    let worker = EmbeddingWorker::start(Arc::clone(&store), Arc::<Toy>::clone(&toy), quick());
    while toy.calls.load(Ordering::Relaxed) == 0 {
        thread::yield_now();
    }
    let status = worker.stop();
    assert_eq!((status.embedded, status.is_idle), (16, false));
    assert_eq!(store.stats().unwrap().vectors, 16);
    assert!(!worker.wait_until_idle(PATIENCE));
    drop(directory);
}
