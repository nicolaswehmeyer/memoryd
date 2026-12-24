//! Hooks that use the store that has called them.

mod common;

use std::borrow::Cow;
use std::cell::Cell;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

use common::{day, document, store_path, turn};
use memoryd::{
    Embedder, Entity, Error, ModelError, Object, Observation, Options, Query, RedactError,
    Redaction, Redactor, Reranker, Result, Store,
};

/// What a hook does with the store.
type Use = fn(&Store) -> Result<()>;

/// Runs `test` on a thread of its own and fails when it does not come to an end.
fn within_time(name: &str, test: impl FnOnce() + Send + 'static) {
    let (done, wait) = channel();
    let thread = thread::spawn(move || {
        test();
        let _ = done.send(());
    });
    match wait.recv_timeout(Duration::from_secs(60)) {
        Err(RecvTimeoutError::Timeout) => panic!("{name} hangs"),
        _ => thread.join().unwrap_or_else(|_| panic!("{name} failed")),
    }
}

fn read(store: &Store) -> Result<()> {
    store.stats()?;
    store.search("heron")?;
    store.history("heron", "nests")?;
    Ok(())
}

/// Uses every way to write, so each is tried from within each.
fn write(store: &Store) -> Result<()> {
    store.put_document(&document("hook", "Title", "From the hook."))?;
    store.put_turns("hook-log", &[turn("user", day(2), "From the hook.")])?;
    store.put_entity(&Entity::new("hook", "Hook"))?;
    let fact = Observation::new("hook", "says", Object::value("hello")).at(day(2));
    store.observe(std::slice::from_ref(&fact))?;
    store.delete_observation(&fact)?;
    store.delete_source("hook-log")?;
    Ok(())
}

thread_local! {
    static IS_IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

/// A hook of every kind. For what it writes itself it does nothing.
struct Curious {
    store: Mutex<Weak<Store>>,
    using: Use,
}

impl Curious {
    fn run(&self) -> Result<()> {
        // Before the store is known, and in the calls the hook makes itself.
        let store = self.store.lock().unwrap().upgrade();
        let Some(store) = store.filter(|_| !IS_IN_HOOK.get()) else {
            return Ok(());
        };
        IS_IN_HOOK.set(true);
        let result = (self.using)(&store);
        IS_IN_HOOK.set(false);
        result
    }
}

impl Redactor for Curious {
    fn redact<'a>(&self, text: &'a str) -> std::result::Result<Cow<'a, str>, RedactError> {
        self.run()?;
        Ok(text.into())
    }
}

impl Embedder for Curious {
    fn model(&self) -> &str {
        "curious"
    }

    fn embed_passages(&self, texts: &[String]) -> std::result::Result<Vec<Vec<f32>>, ModelError> {
        self.run()?;
        Ok(vec![vec![1.0, 0.0]; texts.len()])
    }

    fn embed_query(&self, _: &str) -> std::result::Result<Vec<f32>, ModelError> {
        self.run()?;
        Ok(vec![1.0, 0.0])
    }
}

impl Reranker for Curious {
    fn score(&self, _: &str, passages: &[String]) -> std::result::Result<Vec<f64>, ModelError> {
        self.run()?;
        Ok(vec![0.0; passages.len()])
    }
}

/// Makes `call` on a store with something in it whose hook reads, and on one whose hook writes.
fn with_hooks(name: &'static str, call: fn(&Store, &Curious) -> Result<()>) {
    for (kind, using) in [("reads", read as Use), ("writes", write as Use)] {
        let name = format!("{name} with a hook that {kind}");
        within_time(&name.clone(), move || {
            let directory = tempfile::tempdir().unwrap();
            let hook = Arc::new(Curious {
                store: Mutex::default(),
                using,
            });
            let options = Options::default().redaction(Redaction::Custom(hook.clone()));
            let store = Arc::new(Store::open(store_path(directory.path()), options).unwrap());
            store
                .put_document(&document("a", "Birds", "The heron nests in March."))
                .unwrap();
            store.observe(&[fact()]).unwrap();
            *hook.store.lock().unwrap() = Arc::downgrade(&store);
            call(&store, &hook).unwrap_or_else(|error| panic!("{name}: {error}"));
            // The hook ran, and what it did is there.
            assert_eq!(store.document("hook").is_ok(), kind == "writes", "{name}");
        });
    }
}

fn fact() -> Observation {
    Observation::new("heron", "nests", Object::value("in March")).at(day(1))
}

#[test]
fn storing_documents() {
    with_hooks("put_document", |store, _| {
        store.put_document(&document("b", "Title", "Text."))?;
        assert_eq!(store.document("b")?.text, "Text.");
        Ok(())
    });
    with_hooks("put_documents", |store, _| {
        let documents = [document("b", "", "One."), document("c", "", "Two.")];
        assert_eq!(store.put_documents(&documents)?.len(), 2);
        Ok(())
    });
}

#[test]
fn storing_turns() {
    with_hooks("put_turns", |store, _| {
        let stored = store.put_turns("log", &[turn("user", day(1), "Text.")])?;
        assert_eq!(stored.added, 1);
        Ok(())
    });
}

#[test]
fn storing_and_deleting_facts() {
    with_hooks("put_entity", |store, _| {
        store.put_entity(&Entity::new("b", "Name"))?;
        assert_eq!(store.entity("b")?.name, "Name");
        Ok(())
    });
    with_hooks("observe", |store, _| {
        let fact = Observation::new("b", "is", Object::value("Text.")).at(day(1));
        assert_eq!(store.observe(&[fact])?.added, 1);
        Ok(())
    });
    with_hooks("delete_observation", |store, _| {
        assert_eq!(store.delete_observation(&fact())?.observations, 1);
        Ok(())
    });
}

#[test]
fn embedding_and_reranking() {
    with_hooks("embed_pending", |store, model| {
        assert!(store.embed_pending(model)? >= 1);
        Ok(())
    });
    with_hooks("search_reranked", |store, model| {
        // With vectors, whose cache is filled by the search.
        store.embed_pending(model)?;
        let query = Query::new("heron").vector(vec![1.0, 0.0]);
        assert!(!store.search_reranked(query, model, 5)?.is_empty());
        Ok(())
    });
}

/// The store that is being filled is nobody else's yet, but its file can be opened again.
#[test]
fn importing() {
    within_time("import", || {
        let directory = tempfile::tempdir().unwrap();
        let from = Store::open(directory.path().join("from.db"), Options::default()).unwrap();
        from.put_document(&document("a", "", "The heron nests."))
            .unwrap();
        from.observe(&[fact()]).unwrap();
        let mut export = Vec::new();
        from.export(&mut export).unwrap();

        let path = store_path(directory.path());
        let patience = Options::default().busy_timeout(Duration::from_millis(50));
        let other = Store::open(&path, patience).unwrap();
        let options = Options::with_redactor(move |text: &str| {
            assert_eq!(other.stats().unwrap().documents, 0);
            let written = other.put_document(&document("hook", "", "x"));
            assert!(matches!(written, Err(Error::Busy)));
            text.to_owned()
        });
        let store = Store::import(&path, export.as_slice(), options).unwrap();
        assert_eq!(store.stats().unwrap().documents, 1);
    });
}
