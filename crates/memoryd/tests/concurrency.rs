mod common;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use common::{day, document, paragraph, store, store_path, turn};
use memoryd::{Document, Options, Query, Store};

#[test]
fn a_store_can_be_shared_between_threads() {
    fn assert_shareable<T: Send + Sync>() {}
    assert_shareable::<Store>();
}

#[test]
fn readers_see_whole_writes_while_writing_goes_on() {
    let fixture = store();
    // Every version consists of three passages with the same number in them.
    let version = |n: usize| {
        let text: String = ["one", "two", "three"]
            .iter()
            .map(|name| format!("# {name}\n\nversion{n} {}", paragraph("sandbanks", 500)))
            .collect();
        document("doc", "Doc", &text)
    };
    fixture.store.put_document(&version(0)).unwrap();
    let done = AtomicBool::new(false);
    let reads = thread::scope(|scope| {
        let readers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    let mut reads = 0;
                    while !done.load(Ordering::Relaxed) || reads == 0 {
                        let query = Query {
                            per_source: 3,
                            budget: 100_000,
                            ..Query::new("sandbanks")
                        };
                        let hits = fixture.store.search(&query).unwrap();
                        let text: String = hits.iter().map(|hit| hit.text.as_str()).collect();
                        let versions: Vec<_> = text
                            .split_whitespace()
                            .filter(|word| word.starts_with("version"))
                            .collect();
                        assert_eq!(versions.len(), 3, "{versions:?}");
                        assert!(versions.iter().all(|version| *version == versions[0]));
                        reads += 1;
                    }
                    reads
                })
            })
            .collect();
        for n in 1..60 {
            fixture.store.put_document(&version(n)).unwrap();
        }
        done.store(true, Ordering::Relaxed);
        readers
            .into_iter()
            .map(|reader| reader.join().unwrap())
            .sum::<usize>()
    });
    assert!(reads >= 6);
    assert_eq!(fixture.rows(), (3, 3, 0));
}

#[test]
fn many_can_create_the_same_file() {
    for _ in 0..40 {
        let directory = tempfile::tempdir().unwrap();
        let path = store_path(directory.path());
        thread::scope(|scope| {
            for n in 0..6 {
                let path = &path;
                scope.spawn(move || {
                    let store = Store::open(path, Options::default()).unwrap();
                    store
                        .put_document(&Document::new(format!("d{n}"), "text"))
                        .unwrap();
                });
            }
        });
        let store = Store::open(&path, Options::default()).unwrap();
        assert_eq!(store.stats().unwrap().documents, 6);
    }
}

const CHILD_STORE: &str = "MEMORYD_TEST_STORE";
const CHILD_NAME: &str = "MEMORYD_TEST_NAME";
const DOCUMENTS: usize = 40;

/// Does nothing on its own; `two_processes_share_a_file` runs it in other processes.
#[test]
fn child_process() {
    let (Ok(path), Ok(name)) = (std::env::var(CHILD_STORE), std::env::var(CHILD_NAME)) else {
        return;
    };
    let store = Store::open(path, Options::default()).unwrap();
    for n in 0..DOCUMENTS {
        store
            .put_document(&Document::new(
                format!("{name}-{n}"),
                format!("{name} writes lighthouse {n}."),
            ))
            .unwrap();
        store
            .put_turns(
                "shared",
                &[turn(&name, day(1), &format!("{name} says {n}"))],
            )
            .unwrap();
        store.search(&Query::new("lighthouse")).unwrap();
    }
}

fn spawn(path: &Path, name: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process"])
        .env(CHILD_STORE, path)
        .env(CHILD_NAME, name)
        .spawn()
        .unwrap()
}

#[test]
fn two_processes_share_a_file() {
    let directory = tempfile::tempdir().unwrap();
    let path = store_path(directory.path());
    // Neither finds a file, so they also race to create it.
    let children = [spawn(&path, "alpha"), spawn(&path, "beta")];
    for mut child in children {
        assert!(child.wait().unwrap().success());
    }
    let store = Store::open(&path, Options::default()).unwrap();
    let stats = store.stats().unwrap();
    assert_eq!(stats.documents, 2 * DOCUMENTS as u64);
    assert_eq!(stats.turns, 2 * DOCUMENTS as u64);
    let turns = store.search(&Query::new("beta 17")).unwrap();
    assert!(turns.iter().any(|hit| hit.text == "beta says 17"));
}

#[test]
fn a_reader_elsewhere_delays_the_purge() {
    let fixture = common::store_with(Options {
        busy_timeout: std::time::Duration::from_millis(50),
        ..Options::default()
    });
    fixture
        .store
        .put_document(&document("a", "A", "First."))
        .unwrap();
    fixture
        .store
        .put_document(&document("b", "B", "Second."))
        .unwrap();
    let other = rusqlite::Connection::open(fixture.path()).unwrap();
    other
        .execute_batch("BEGIN; SELECT count(*) FROM passages;")
        .unwrap();
    assert!(!fixture.store.delete_source("a").unwrap().purged);
    other.execute_batch("COMMIT").unwrap();
    assert!(fixture.store.delete_source("b").unwrap().purged);
}
