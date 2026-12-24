//! Helpers shared by the integration tests.
#![allow(dead_code, reason = "every test binary uses a part of these")]

use std::path::{Path, PathBuf};

use memoryd::{Document, Hit, Options, Query, Store, Timestamp, Turn};

pub struct Fixture {
    pub store: Store,
    directory: tempfile::TempDir,
}

impl Fixture {
    pub fn path(&self) -> PathBuf {
        store_path(self.directory.path())
    }

    /// The store and the folder that is removed when it is dropped.
    pub fn into_parts(self) -> (Store, tempfile::TempDir) {
        (self.store, self.directory)
    }

    /// Reads a number from the file behind the back of the library.
    pub fn count(&self, sql: &str) -> i64 {
        let connection = rusqlite::Connection::open(self.path()).unwrap();
        connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    /// Rows of the passages, their index entries and their vectors.
    pub fn rows(&self) -> (i64, i64, i64) {
        (
            self.count("SELECT count(*) FROM passages"),
            self.count("SELECT count(*) FROM passages_fts_docsize"),
            self.count("SELECT count(*) FROM vectors"),
        )
    }

    pub fn search(&self, text: &str) -> Vec<Hit> {
        self.store.search(&Query::new(text)).unwrap()
    }

    pub fn references(&self, text: &str) -> Vec<String> {
        references(&self.search(text))
    }
}

pub fn store_path(directory: &Path) -> PathBuf {
    directory.join("memory.db")
}

pub fn store() -> Fixture {
    store_with(Options::default())
}

pub fn store_with(options: Options) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(store_path(directory.path()), options).unwrap();
    Fixture { store, directory }
}

pub fn references(hits: &[Hit]) -> Vec<String> {
    hits.iter().map(|hit| hit.reference.to_string()).collect()
}

pub fn time(text: &str) -> Timestamp {
    text.parse().unwrap()
}

pub fn day(day: u32) -> Timestamp {
    time(&format!("2026-01-{day:02}T12:00:00Z"))
}

pub fn document(id: &str, title: &str, text: &str) -> Document {
    Document {
        title: Some(title.to_owned()),
        time: Some(day(1)),
        ..Document::new(id, text)
    }
}

pub fn turn(role: &str, at: Timestamp, text: &str) -> Turn {
    Turn {
        time: Some(at),
        ..Turn::new(role, text)
    }
}

/// A paragraph of at least `chars` characters about `topic`.
pub fn paragraph(topic: &str, chars: usize) -> String {
    let mut text = String::new();
    let mut n = 0;
    while text.chars().count() < chars {
        n += 1;
        text.push_str(&format!("Sentence {n} says a little about {topic}. "));
    }
    text.push_str("\n\n");
    text
}
