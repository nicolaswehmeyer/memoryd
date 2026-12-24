//! Closing a store that other threads are using.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use common::{day, document, store, store_path, turn};
use memoryd::{
    Embedder, Entity, Error, Filter, ModelError, NeighborQuery, Object, Observation, Options,
    PassageSizes, PassageVector, Query, RedactError, Redactor, RelationSpec, Rendering, Reranker,
    Store,
};

/// How often a race is run.
const ROUNDS: usize = 300;

/// A hook that says when it runs and does not return before it is told to.
struct Slow {
    started: Mutex<Sender<()>>,
    go_on: Mutex<Receiver<()>>,
}

/// The other end of it.
struct Remote {
    started: Receiver<()>,
    go_on: Sender<()>,
}

fn slow() -> (Slow, Remote) {
    let (started, has_started) = channel();
    let (go_on, wait) = channel();
    let slow = Slow {
        started: started.into(),
        go_on: wait.into(),
    };
    let remote = Remote {
        started: has_started,
        go_on,
    };
    (slow, remote)
}

impl Slow {
    fn pause(&self) {
        self.started.lock().unwrap().send(()).unwrap();
        self.go_on.lock().unwrap().recv().unwrap();
    }
}

impl Redactor for Slow {
    fn redact<'a>(&self, text: &'a str) -> Result<std::borrow::Cow<'a, str>, RedactError> {
        if text.contains("slow") {
            self.pause();
        }
        Ok(text.into())
    }
}

impl Embedder for Slow {
    fn model(&self) -> &str {
        "slow"
    }

    fn embed_passages(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        self.pause();
        Ok(vec![vec![1.0, 0.0]; texts.len()])
    }

    fn embed_query(&self, _: &str) -> Result<Vec<f32>, ModelError> {
        Ok(vec![1.0, 0.0])
    }
}

impl Reranker for Slow {
    fn score(&self, _: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
        self.pause();
        Ok(vec![0.0; passages.len()])
    }
}

/// Closes the store while `call` is inside its hook, and returns what the call gave.
fn close_during<T: Send>(
    store: &Store,
    remote: &Remote,
    call: impl FnOnce() -> memoryd::Result<T> + Send,
) -> memoryd::Result<T> {
    thread::scope(|scope| {
        let call = scope.spawn(call);
        remote.started.recv().unwrap();
        let close = scope.spawn(|| store.close());
        // New calls fail as soon as the closing has begun.
        while store.vector_model().is_ok() {
            thread::yield_now();
        }
        assert!(!close.is_finished());
        remote.go_on.send(()).unwrap();
        let result = call.join().unwrap();
        close.join().unwrap().unwrap();
        result
    })
}

#[test]
fn a_write_with_a_slow_hook_ends_before_the_store_closes() {
    for _ in 0..ROUNDS / 10 {
        let (hook, remote) = slow();
        let directory = tempfile::tempdir().unwrap();
        let path = store_path(directory.path());
        let store = Store::open(&path, Options::with_redactor(hook)).unwrap();
        let stored = close_during(&store, &remote, || {
            store.put_document(&document("a", "", "slow"))
        });
        assert_eq!(stored.unwrap().added, 1);
        let again = Store::open(&path, Options::default()).unwrap();
        assert_eq!(again.document("a").unwrap().text, "slow");
    }
}

#[test]
fn embedding_goes_on_to_its_end() {
    for _ in 0..ROUNDS / 10 {
        let (model, remote) = slow();
        let fixture = store();
        // More than one batch, so the call goes back to the store after the model has run.
        let turns: Vec<_> = (0..300)
            .map(|n| turn("user", day(1), &format!("Line {n}.")))
            .collect();
        fixture.store.put_turns("log", &turns).unwrap();
        // The second batch does not wait for anybody.
        remote.go_on.send(()).unwrap();
        let store = &fixture.store;
        let embedded = close_during(store, &remote, || store.embed_pending(&model));
        assert_eq!(embedded.unwrap(), 300);
        let again = Store::open(fixture.path(), Options::default()).unwrap();
        assert_eq!(again.stats().unwrap().vectors, 300);
    }
}

#[test]
fn a_search_with_a_slow_model_keeps_its_result() {
    let (model, remote) = slow();
    let fixture = store();
    let store = &fixture.store;
    store
        .put_document(&document("a", "", "The heron nests."))
        .unwrap();
    let hits = close_during(store, &remote, || store.search_reranked("heron", &model, 5));
    assert_eq!(hits.unwrap().len(), 1);
}

/// Every call either did its work and says so, or did nothing.
#[test]
fn what_races_a_close_tells_the_truth() {
    for round in 0..ROUNDS {
        let fixture = store();
        let store = &fixture.store;
        store.put_document(&document("old", "", "old")).unwrap();
        let go = AtomicBool::new(false);
        let wait = || {
            while !go.load(Ordering::Acquire) {
                std::hint::spin_loop()
            }
        };
        let (deleted, stored) = thread::scope(|scope| {
            let delete = scope.spawn(|| {
                wait();
                store.delete_source("old")
            });
            let put = scope.spawn(|| {
                wait();
                store.put_document(&document("new", "", "new"))
            });
            let close = scope.spawn(|| {
                wait();
                // At another moment of the calls in each round.
                thread::sleep(Duration::from_micros(round as u64 * 3));
                store.close()
            });
            go.store(true, Ordering::Release);
            close.join().unwrap().unwrap();
            (delete.join().unwrap(), put.join().unwrap())
        });
        let again = Store::open(fixture.path(), Options::default()).unwrap();
        for (is_ok, has_happened) in [
            (deleted.is_ok(), again.source("old").is_err()),
            (stored.is_ok(), again.source("new").is_ok()),
        ] {
            assert_eq!(is_ok, has_happened, "round {round}");
        }
        for error in [deleted.err(), stored.err()].into_iter().flatten() {
            assert!(matches!(error, Error::Closed), "round {round}: {error}");
        }
    }
}

#[test]
fn a_hook_can_use_the_store_but_not_close_it() {
    /// Calls the store it belongs to.
    #[derive(Default)]
    struct Curious(Mutex<Weak<Store>>);
    impl Redactor for Curious {
        fn redact<'a>(&self, text: &'a str) -> Result<std::borrow::Cow<'a, str>, RedactError> {
            if let Some(store) = self.0.lock().unwrap().upgrade() {
                assert!(matches!(store.close(), Err(Error::CloseInCall)));
                store.stats()?;
            }
            Ok(text.into())
        }
    }
    let hook = Arc::new(Curious::default());
    let options = Options::default().redaction(memoryd::Redaction::Custom(hook.clone()));
    let directory = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(store_path(directory.path()), options).unwrap());
    *hook.0.lock().unwrap() = Arc::downgrade(&store);
    store.put_document(&document("a", "", "a")).unwrap();
    // The refused attempts have changed nothing.
    assert_eq!(store.stats().unwrap().documents, 1);
    store.close().unwrap();
}

#[test]
fn a_call_inside_a_running_one_still_works_while_the_store_closes() {
    /// Asks the store after it was told to go on, which is after the closing has begun.
    struct Late<'a>(Slow, &'a Store);
    impl Reranker for Late<'_> {
        fn score(&self, _: &str, passages: &[String]) -> Result<Vec<f64>, ModelError> {
            self.0.pause();
            assert_eq!(self.1.stats()?.documents, 1);
            Ok(vec![0.0; passages.len()])
        }
    }
    let (hook, remote) = slow();
    let fixture = store();
    let store = &fixture.store;
    store
        .put_document(&document("a", "", "The heron nests."))
        .unwrap();
    let late = Late(hook, store);
    let model = std::panic::AssertUnwindSafe(&late);
    let hits = close_during(store, &remote, || store.search_reranked("heron", *model, 5));
    assert_eq!(hits.unwrap().len(), 1);
}

#[test]
fn every_call_after_the_close_says_so() {
    let fixture = store();
    let s = &fixture.store;
    s.put_document(&document("a", "", "a")).unwrap();
    s.close().unwrap();
    // Once more does nothing, and the file is complete without its log.
    s.close().unwrap();
    assert!(!fixture.path().with_extension("db-wal").exists());

    let filter = Filter::default();
    let fact = Observation::new("a", "is", Object::value("b")).at(day(1));
    let passage = "doc:a#0".parse().unwrap();
    let said = "turn:a#0".parse().unwrap();
    let copy = fixture.path().with_file_name("copy.db");
    let (model, _remote) = slow();
    let calls: Vec<(&str, memoryd::Result<()>)> = vec![
        ("backup", s.backup(&copy)),
        ("export", s.export(Vec::new())),
        ("stats", s.stats().map(drop)),
        ("set_languages", s.set_languages(&[])),
        (
            "set_passage_sizes",
            s.set_passage_sizes(&PassageSizes::default()),
        ),
        ("purge", s.purge().map(drop)),
        (
            "put_document",
            s.put_document(&document("b", "", "b")).map(drop),
        ),
        ("put_documents", s.put_documents(&[]).map(drop)),
        ("put_turns", s.put_turns("c", &[]).map(drop)),
        ("delete_source", s.delete_source("a").map(drop)),
        ("delete_turn", s.delete_turn(&said).map(drop)),
        ("document", s.document("a").map(drop)),
        ("turns", s.turns("a").map(drop)),
        ("source", s.source("a").map(drop)),
        ("collections", s.collections(&filter).map(drop)),
        ("sources", s.sources(&filter, 1).map(drop)),
        ("search", s.search("a").map(drop)),
        (
            "search_reranked",
            s.search_reranked("a", &model, 1).map(drop),
        ),
        ("context", s.context("a").map(drop)),
        (
            "render",
            s.render(Vec::new(), &Rendering::default()).map(drop),
        ),
        ("open_item", s.open_item(&passage).map(drop)),
        (
            "put_vectors",
            s.put_vectors("m", &[PassageVector::new(passage.clone(), vec![1.0])]),
        ),
        ("vector_model", s.vector_model().map(drop)),
        ("set_min_similarity", s.set_min_similarity(None)),
        ("pending_vectors", s.pending_vectors(1).map(drop)),
        ("embed_pending", s.embed_pending(&model).map(drop)),
        ("clear_vectors", s.clear_vectors().map(drop)),
        ("put_entity", s.put_entity(&Entity::new("a", "a"))),
        ("observe", s.observe(std::slice::from_ref(&fact)).map(drop)),
        (
            "declare_relation",
            s.declare_relation(&RelationSpec::state("is")),
        ),
        ("relations", s.relations().map(drop)),
        ("entity", s.entity("a").map(drop)),
        ("entities", s.entities(None, 1).map(drop)),
        ("find_entities", s.find_entities("a", 1).map(drop)),
        ("link", s.link("a").map(drop)),
        (
            "neighbors",
            s.neighbors("a", &NeighborQuery::default()).map(drop),
        ),
        ("history", s.history("a", "is").map(drop)),
        ("merge", s.merge("a", "b")),
        ("unmerge", s.unmerge("a")),
        ("delete_observation", s.delete_observation(&fact).map(drop)),
        ("delete_entity", s.delete_entity("a").map(drop)),
    ];
    // All public methods with `&self` but `close`.
    assert_eq!(calls.len(), 41);
    for (name, result) in calls {
        assert!(matches!(result, Err(Error::Closed)), "{name}: {result:?}");
    }
    assert!(!copy.exists());
    let again = Store::open(fixture.path(), Options::default()).unwrap();
    assert_eq!(again.search(Query::new("a")).unwrap().len(), 1);
}
