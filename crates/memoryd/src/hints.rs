//! Text of the caller that helps to find an item and is never returned.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::index;
use crate::redact::{Redaction, RedactionPass};
use crate::sources::{self, Scope, item_text};
use crate::{Error, Filter, Origin, Reference, Result, SourceKind, vectors};

/// The number that stands for the source as a whole.
const WHOLE_SOURCE: i64 = -1;

/// Words that help to find an item: synonyms, keywords, or the questions it answers, written by the application or by a
/// model.
///
/// They are searched like the text, in a column with a [weight](crate::ColumnWeights::hints) of its own, and count as
/// [evidence](crate::Scores::evidence). No call returns them as part of a hit, an item or a context;
/// [`Store::hint`](crate::Store::hint) and an export do. They do not count for the length of a text.
///
/// ```
/// use memoryd::{Document, Hint, Options, Origin, Store};
///
/// # let directory = tempfile::tempdir().unwrap();
/// # let store = Store::open(directory.path().join("memory.db"), Options::default())?;
/// let stored = store.put_document(&Document::new("trip", "We take the 7:40 from platform 3."))?;
/// assert!(store.search("When does the train leave?")?.is_empty());
///
/// let target = Origin::Item(stored.references[0].clone());
/// store.put_hints(&[Hint::new(target, "train departure, railway station")])?;
/// let hits = store.search("When does the train leave?")?;
/// assert_eq!(hits[0].text, "We take the 7:40 from platform 3.");
/// # Ok::<(), memoryd::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint {
    /// A passage, a turn, or a source as a whole. What is said about a source counts for every passage of it, like its
    /// title.
    pub target: Origin,
    /// Any text; only its words matter. Redacted like other text. An empty one says that there is nothing to add, so
    /// that [`Store::pending_hints`](crate::Store::pending_hints) does not list the item again.
    pub text: String,
}

impl Hint {
    /// Hints for an item or a source.
    pub fn new(target: Origin, text: impl Into<String>) -> Self {
        Self {
            target,
            text: text.into(),
        }
    }
}

/// A passage or a turn without hints of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PendingHint {
    /// The passage or turn.
    pub reference: Reference,
    /// Title of the source.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `; empty if there are none.
    pub heading: String,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage, or the whole turn.
    pub text: String,
}

/// Hints that were checked and redacted, which needs no transaction.
pub(crate) fn check(redaction: &Redaction, hints: &[Hint]) -> Result<Vec<Hint>> {
    let mut redaction = RedactionPass::new(redaction);
    hints
        .iter()
        .map(|hint| {
            let text = redaction.text(&hint.text)?;
            sources::check_optional_text("hint.text", Some(&text))?;
            Ok(Hint::new(hint.target.clone(), text))
        })
        .collect()
}

/// Returns how many were not stored like this already. With `embedded` the vectors of what changed are out of date.
pub(crate) fn put(connection: &Connection, hints: &[Hint], embedded: bool) -> Result<usize> {
    let mut changed = 0;
    for hint in hints {
        let (source, n) = place(connection, &hint.target)?;
        if text(connection, source, n)?.as_deref() == Some(hint.text.as_str()) {
            continue;
        }
        change(connection, source, n, embedded, || {
            connection
                .prepare_cached(
                    "INSERT INTO hints (source_id, n, text) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (source_id, n) DO UPDATE SET text = excluded.text",
                )?
                .execute(params![source, n, hint.text])?;
            Ok(())
        })?;
        changed += 1;
    }
    Ok(changed)
}

/// Returns how many there were.
pub(crate) fn delete(connection: &Connection, targets: &[Origin], embedded: bool) -> Result<usize> {
    let mut deleted = 0;
    for target in targets {
        let (source, n) = place(connection, target)?;
        if text(connection, source, n)?.is_none() {
            continue;
        }
        change(connection, source, n, embedded, || {
            connection
                .prepare_cached("DELETE FROM hints WHERE source_id = ?1 AND n = ?2")?
                .execute([source, n])?;
            Ok(())
        })?;
        deleted += 1;
    }
    Ok(deleted)
}

/// Removes what is left of the hints of a source whose passages are gone.
pub(crate) fn delete_of_source(connection: &Connection, source: i64) -> Result<usize> {
    Ok(connection
        .prepare_cached("DELETE FROM hints WHERE source_id = ?1")?
        .execute([source])?)
}

pub(crate) fn get(connection: &Connection, target: &Origin) -> Result<Option<String>> {
    let (source, n) = place(connection, target)?;
    text(connection, source, n)
}

/// What the index has for a piece of an item, for a model that reads it too.
pub(crate) fn of_passage(
    connection: &Connection,
    source: i64,
    n: u32,
    part: u32,
) -> Result<Option<String>> {
    let whole = text(connection, source, WHOLE_SOURCE)?;
    // The first piece stands for a long turn.
    let own = if part == 0 {
        text(connection, source, i64::from(n))?
    } else {
        None
    };
    let said: Vec<String> = whole
        .into_iter()
        .chain(own)
        .filter(|text| !text.is_empty())
        .collect();
    Ok(Some(said.join("\n")).filter(|text| !text.is_empty()))
}

/// Every hint of a source, that of the source itself first.
pub(crate) fn of_source(
    connection: &Connection,
    kind: SourceKind,
    id: &str,
    source: i64,
) -> Result<Vec<Hint>> {
    let mut statement =
        connection.prepare_cached("SELECT n, text FROM hints WHERE source_id = ?1 ORDER BY n")?;
    let hints = statement.query_map([source], |row| {
        let target = match row.get(0)? {
            WHOLE_SOURCE => Origin::Source(id.to_owned()),
            _ => Origin::Item(kind.item(id, row.get(0)?)),
        };
        Ok(Hint::new(target, row.get::<_, String>(1)?))
    })?;
    Ok(hints.collect::<rusqlite::Result<_>>()?)
}

/// Oldest sources first.
pub(crate) fn pending(
    connection: &Connection,
    filter: &Filter,
    limit: usize,
) -> Result<Vec<PendingHint>> {
    let scope = Scope::resolve(connection, filter)?;
    // Walks through an index that has all of this, so that what has hints already costs little.
    let mut statement = connection.prepare_cached(
        "SELECT p.id, p.source_id, p.n FROM passages p \
         WHERE p.part = 0 AND NOT EXISTS \
         (SELECT 1 FROM hints h WHERE h.source_id = p.source_id AND h.n = p.n) \
         ORDER BY p.source_id, p.n",
    )?;
    let mut rows = statement.query([])?;
    let mut pending = Vec::new();
    while pending.len() < limit
        && let Some(row) = rows.next()?
    {
        let (passage, source, n): (i64, i64, u32) = (row.get(0)?, row.get(1)?, row.get(2)?);
        if scope.allows(source, passage) {
            pending.push(describe(connection, passage, source, n)?);
        }
    }
    Ok(pending)
}

fn describe(connection: &Connection, passage: i64, source: i64, n: u32) -> Result<PendingHint> {
    let mut statement = connection.prepare_cached(
        "SELECT s.kind, s.name, s.title, p.heading, t.role, t.author \
         FROM passages p JOIN sources s ON s.id = p.source_id \
         LEFT JOIN turns t ON t.source_id = p.source_id AND t.n = p.n WHERE p.id = ?1",
    )?;
    let mut rows = statement.query([passage])?;
    let row = rows
        .next()?
        .ok_or_else(|| Error::corrupt("a passage has no source"))?;
    let kind = SourceKind::parse(&row.get::<_, String>(0)?)?;
    Ok(PendingHint {
        reference: kind.item(&row.get::<_, String>(1)?, n),
        title: row.get(2)?,
        heading: row.get(3)?,
        role: row.get(4)?,
        author: row.get(5)?,
        text: item_text(connection, source, n)?,
    })
}

/// The row id of the source and the number under which the hints of the target are kept.
fn place(connection: &Connection, target: &Origin) -> Result<(i64, i64)> {
    match target {
        Origin::Source(id) => {
            let source = sources::find(connection, id)?.ok_or_else(|| Error::missing_source(id))?;
            Ok((source.id, WHOLE_SOURCE))
        }
        Origin::Item(Reference::Entity { .. }) => Err(Error::invalid(
            "hint.target",
            "must be a passage, a turn or a source",
        )),
        Origin::Item(reference) => {
            let (source, n) = sources::resolve(connection, reference)?;
            Ok((source, i64::from(n)))
        }
    }
}

fn text(connection: &Connection, source: i64, n: i64) -> Result<Option<String>> {
    Ok(connection
        .prepare_cached("SELECT text FROM hints WHERE source_id = ?1 AND n = ?2")?
        .query_row([source, n], |row| row.get(0))
        .optional()?)
}

/// Keeps the text index, and on request the list of what has to be embedded, in step with a change to the hints.
fn change(
    connection: &Connection,
    source: i64,
    n: i64,
    embedded: bool,
    write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let items = u32::try_from(n).map_or(0..=u32::MAX, |n| n..=n);
    index::replace_entries(connection, source, items.clone(), write)?;
    if embedded {
        vectors::ask_again(connection, source, items)?;
    }
    Ok(())
}
