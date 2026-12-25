//! Passages under consideration and the filter they have to pass.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::rc::Rc;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::sources::{Scope, parse_meta, timestamp};
use crate::{ItemKind, Reference, Result, SourceKind, Timestamp};

/// A passage with a score; the order puts higher scores first and older passages first among equals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scored {
    pub(crate) passage: i64,
    pub(crate) source: i64,
    pub(crate) score: f64,
}

impl Eq for Scored {}

impl Ord for Scored {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then(other.passage.cmp(&self.passage))
    }
}

impl PartialOrd for Scored {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The best `limit` that `accept` lets through. Looks at as few as possible, because checking one costs a query.
pub(crate) fn take_best(
    scores: Vec<Scored>,
    limit: usize,
    accept: &mut dyn FnMut(&Scored) -> Result<bool>,
) -> Result<Vec<Scored>> {
    let mut heap = BinaryHeap::from(scores);
    let mut best = Vec::new();
    while best.len() < limit
        && let Some(scored) = heap.pop()
    {
        if accept(&scored)? {
            best.push(scored);
        }
    }
    Ok(best)
}

/// Everything about a passage but its text.
#[derive(Debug)]
pub(super) struct Candidate {
    pub(super) id: i64,
    pub(super) source_id: i64,
    pub(super) kind: SourceKind,
    pub(super) source: String,
    pub(super) title: Option<String>,
    pub(super) collection: Option<String>,
    pub(super) position: i64,
    pub(super) n: u32,
    pub(super) heading: String,
    pub(super) time: Timestamp,
    pub(super) role: Option<String>,
    pub(super) author: Option<String>,
    pub(super) key: Option<String>,
    /// Whether it is a piece of a long turn, which has others.
    pub(super) is_piece: bool,
}

impl Candidate {
    pub(super) fn reference(&self) -> Reference {
        self.kind.item(&self.source, self.n)
    }

    pub(super) fn text(&self, connection: &Connection) -> Result<String> {
        Ok(connection
            .prepare_cached("SELECT text FROM passages WHERE id = ?1")?
            .query_row([self.id], |row| row.get(0))?)
    }

    /// The metadata of the source and that of the turn.
    pub(super) fn metadata(&self, connection: &Connection) -> Result<(Value, Value)> {
        let (source, turn) = connection
            .prepare_cached(
                "SELECT s.metadata, t.metadata FROM sources s \
                 LEFT JOIN turns t ON t.source_id = s.id AND t.n = ?2 WHERE s.id = ?1",
            )?
            .query_row(params![self.source_id, self.n], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        Ok((parse_meta(source)?, parse_meta(turn)?))
    }

    pub(super) fn item_kind(&self) -> ItemKind {
        match self.kind {
            SourceKind::Document => ItemKind::Document,
            SourceKind::Conversation => ItemKind::Turn,
        }
    }
}

/// Loads candidates once.
pub(super) struct Candidates<'a> {
    connection: &'a Connection,
    scope: Rc<Scope>,
    /// `None` for a passage that does not exist in this snapshot or does not pass the filter.
    loaded: HashMap<i64, Option<Rc<Candidate>>>,
}

impl<'a> Candidates<'a> {
    pub(super) fn new(connection: &'a Connection, scope: Scope) -> Self {
        Self {
            connection,
            scope: Rc::new(scope),
            loaded: HashMap::new(),
        }
    }

    /// What the filter lets through.
    pub(super) fn scope(&self) -> Rc<Scope> {
        Rc::clone(&self.scope)
    }

    pub(super) fn get(&mut self, passage: i64) -> Result<Option<Rc<Candidate>>> {
        if let Some(known) = self.loaded.get(&passage) {
            return Ok(known.clone());
        }
        let candidate = load(self.connection, passage)?
            .filter(|candidate| self.scope.allows(candidate.source_id, passage))
            .map(Rc::new);
        self.loaded.insert(passage, candidate.clone());
        Ok(candidate)
    }

    /// The best passages of one channel, at most `per_source` of the same source.
    pub(super) fn best(
        &mut self,
        limit: usize,
        per_source: usize,
        ranking: impl FnOnce(usize, &mut dyn FnMut(&Scored) -> Result<bool>) -> Result<Vec<Scored>>,
    ) -> Result<Vec<Scored>> {
        let mut taken: HashMap<i64, usize> = HashMap::new();
        ranking(limit, &mut |scored| {
            let taken = taken.entry(scored.source).or_default();
            // Loading costs a query, and a long source can have thousands of matches.
            if *taken == per_source || self.get(scored.passage)?.is_none() {
                return Ok(false);
            }
            *taken += 1;
            Ok(true)
        })
    }
}

fn load(connection: &Connection, passage: i64) -> Result<Option<Candidate>> {
    let row = connection
        .prepare_cached(
            "SELECT p.source_id, s.kind, s.name, s.title, s.collection, p.position, p.n, p.heading, \
                    coalesce(t.time, s.updated), t.role, t.author, t.key, \
                    EXISTS (SELECT 1 FROM passages o WHERE o.source_id = p.source_id AND o.n = p.n AND o.part = 1) \
             FROM passages p JOIN sources s ON s.id = p.source_id \
             LEFT JOIN turns t ON t.source_id = p.source_id AND t.n = p.n WHERE p.id = ?1",
        )?
        .query_row([passage], |row| {
            Ok((
                row.get::<_, String>(1)?,
                Candidate {
                    id: passage,
                    source_id: row.get(0)?,
                    kind: SourceKind::Document,
                    source: row.get(2)?,
                    title: row.get(3)?,
                    collection: row.get(4)?,
                    position: row.get(5)?,
                    n: row.get(6)?,
                    heading: row.get(7)?,
                    time: timestamp(row, 8)?,
                    role: row.get(9)?,
                    author: row.get(10)?,
                    key: row.get(11)?,
                    is_piece: row.get(12)?,
                },
            ))
        })
        .optional()?;
    row.map(|(kind, candidate)| {
        Ok(Candidate {
            kind: SourceKind::parse(&kind)?,
            ..candidate
        })
    })
    .transpose()
}
