mod common;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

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
                            budget: None,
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
        store.search(Query::new("lighthouse")).unwrap();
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
    let turns = store.search(Query::new("beta 17")).unwrap();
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

/// Takes the first bytes of an export and then waits until it is told to go on.
struct Stalled {
    started: mpsc::Sender<()>,
    go_on: mpsc::Receiver<()>,
    waiting: bool,
}

impl std::io::Write for Stalled {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.waiting {
            self.waiting = false;
            self.started.send(()).unwrap();
            self.go_on.recv().unwrap();
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An export that takes long is a reader that keeps the log in use. Neither a deletion nor another writer waits for it.
#[test]
fn a_long_read_holds_up_nobody() {
    let fixture = store();
    let documents: Vec<_> = (0..200)
        .map(|n| document(&format!("d{n}"), "", &paragraph("sandbanks", 800)))
        .collect();
    fixture.store.put_documents(&documents).unwrap();
    let (started, wait_for_start) = mpsc::channel();
    let (go_on, wait_to_go_on) = mpsc::channel();
    thread::scope(|scope| {
        // Dropped when an assertion fails, which lets the export end.
        let go_on = go_on;
        let store = &fixture.store;
        let export = scope.spawn(move || {
            store.export(Stalled {
                started,
                go_on: wait_to_go_on,
                waiting: true,
            })
        });
        wait_for_start.recv().unwrap();

        // Much less than the busy timeout of ten seconds, and much more than the calls need.
        let limit = Duration::from_secs(3);
        let start = Instant::now();
        let deletion = scope.spawn(|| store.delete_source("d5").unwrap());
        store
            .put_document(&document("new", "", "Meanwhile."))
            .unwrap();
        assert!(!deletion.join().unwrap().purged);
        assert!(start.elapsed() < limit, "{:?}", start.elapsed());

        // Whoever insists on an empty log waits, but the others still do not.
        let purge = scope.spawn(|| store.purge().unwrap());
        thread::sleep(Duration::from_millis(50));
        let start = Instant::now();
        store
            .put_document(&document("newer", "", "Meanwhile."))
            .unwrap();
        assert!(start.elapsed() < limit, "{:?}", start.elapsed());
        go_on.send(()).unwrap();
        assert!(purge.join().unwrap());
        export.join().unwrap().unwrap();
    });
}

#[test]
fn a_backup_during_writes_is_a_store_as_it_was_at_one_moment() {
    let fixture = store();
    // Each write replaces both documents, so a mixture of two moments would show.
    let version = |n: usize| {
        let text = format!("version{n} {}", paragraph("sandbanks", 3000));
        [document("a", "", &text), document("b", "", &text)]
    };
    fixture.store.put_documents(&version(0)).unwrap();
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut n = 0;
            while !done.load(Ordering::Relaxed) {
                n += 1;
                fixture.store.put_documents(&version(n)).unwrap();
                if n % 7 == 0 {
                    fixture.store.delete_source("a").unwrap();
                    fixture.store.put_documents(&version(n)).unwrap();
                }
            }
            n
        });
        for n in 0..12 {
            let path = fixture.path().with_file_name(format!("copy{n}.db"));
            fixture.store.backup(&path).unwrap();
            let copy = Store::open(&path, Options::default()).unwrap();
            let b = copy.document("b").unwrap();
            if let Ok(a) = copy.document("a") {
                assert_eq!(a.text, b.text);
            }
            // The copy is a store like any other: its index works and takes changes.
            assert!(
                !copy
                    .search(Query::new("version sandbanks"))
                    .unwrap()
                    .is_empty()
            );
            copy.delete_source("b").unwrap();
        }
        done.store(true, Ordering::Relaxed);
        assert!(writer.join().unwrap() > 1);
    });
}

#[test]
fn closing_waits_for_running_calls_and_ends_later_ones() {
    /// Tells the test when it runs, and does not return before it is told to.
    struct Slow {
        started: std::sync::mpsc::Sender<()>,
        go_on: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl memoryd::Reranker for Slow {
        fn score(&self, _: &str, passages: &[String]) -> Result<Vec<f64>, memoryd::ModelError> {
            self.started.send(())?;
            self.go_on.lock().map_err(|_| "poisoned")?.recv()?;
            Ok(vec![0.0; passages.len()])
        }
    }
    let fixture = store();
    let store = &fixture.store;
    store
        .put_document(&common::document("a", "", "The heron nests."))
        .unwrap();
    let (started, has_started) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel();
    let slow = Slow {
        started,
        go_on: wait.into(),
    };
    std::thread::scope(|scope| {
        let search = scope.spawn(|| store.search_reranked("heron", &slow, 5));
        has_started.recv().unwrap();
        let close = scope.spawn(|| store.close());
        // New calls fail as soon as the closing has begun, while the search still runs.
        while store.stats().is_ok() {
            std::thread::yield_now();
        }
        assert!(!close.is_finished());
        go_on.send(()).unwrap();
        assert_eq!(search.join().unwrap().unwrap().len(), 1);
        close.join().unwrap().unwrap();
    });
    assert!(matches!(store.search("heron"), Err(memoryd::Error::Closed)));
    assert!(matches!(store.purge(), Err(memoryd::Error::Closed)));
    assert!(matches!(
        store.put_document(&common::document("b", "", "b")),
        Err(memoryd::Error::Closed)
    ));
    // Once more does nothing, and the file is complete without its log.
    store.close().unwrap();
    assert!(!fixture.path().with_extension("db-wal").exists());
    let again = memoryd::Store::open(fixture.path(), memoryd::Options::default()).unwrap();
    assert_eq!(again.search("heron").unwrap().len(), 1);
}
