//! Writing, listing and deleting documents and conversations.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;

use crate::db::index::{self, NewPassage};
use crate::db::meta;
use crate::model::check_key;
use crate::passage::{self, Passage};
use crate::redact::RedactionPass;
use crate::{
    Conversation, Deleted, Document, Error, Filter, ItemKind, Options, Reference, Result,
    SourceInfo, SourceKind, Stored, Timestamp, Turn, graph,
};

/// The row of a source as far as writing needs it.
pub(crate) struct SourceRow {
    pub(crate) id: i64,
    pub(crate) kind: SourceKind,
    pub(crate) title: Option<String>,
    collection: Option<String>,
    created: Timestamp,
    updated: Timestamp,
    meta: Option<String>,
    next_n: u32,
}

pub(crate) fn find(connection: &Connection, name: &str) -> Result<Option<SourceRow>> {
    let row = connection
        .prepare_cached(
            "SELECT id, kind, title, collection, created, updated, meta, next_n \
             FROM sources WHERE name = ?1",
        )?
        .query_row([name], |row| {
            Ok((
                row.get::<_, String>(1)?,
                SourceRow {
                    id: row.get(0)?,
                    kind: SourceKind::Document,
                    title: row.get(2)?,
                    collection: row.get(3)?,
                    created: timestamp(row, 4)?,
                    updated: timestamp(row, 5)?,
                    meta: row.get(6)?,
                    next_n: row.get(7)?,
                },
            ))
        })
        .optional()?;
    row.map(|(kind, row)| {
        Ok(SourceRow {
            kind: SourceKind::parse(&kind)?,
            ..row
        })
    })
    .transpose()
}

/// Reads a column of milliseconds.
pub(crate) fn timestamp(row: &Row<'_>, column: usize) -> rusqlite::Result<Timestamp> {
    let millis: i64 = row.get(column)?;
    Timestamp::from_millis(millis)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, millis))
}

pub(crate) fn parse_meta(text: Option<String>) -> Result<Value> {
    match text {
        None => Ok(Value::Null),
        Some(text) => serde_json::from_str(&text)
            .map_err(|error| Error::corrupt(format!("stored JSON does not parse: {error}"))),
    }
}

pub(crate) fn meta_text(meta: &Value) -> Option<String> {
    (!meta.is_null()).then(|| meta.to_string())
}

fn check_labels(id: &str, collection: Option<&str>) -> Result<()> {
    check_key("id", id)?;
    collection.map_or(Ok(()), |label| check_key("collection", label))
}

fn find_of_kind(
    connection: &Connection,
    id: &str,
    expected: SourceKind,
) -> Result<Option<SourceRow>> {
    match find(connection, id)? {
        Some(row) if row.kind != expected => Err(Error::SourceKindMismatch {
            id: id.to_owned(),
            expected,
            actual: row.kind,
        }),
        found => Ok(found),
    }
}

pub(crate) struct NewSource<'a> {
    pub(crate) kind: SourceKind,
    pub(crate) name: &'a str,
    pub(crate) title: Option<&'a str>,
    pub(crate) collection: Option<&'a str>,
    pub(crate) created: Timestamp,
    pub(crate) updated: Timestamp,
    pub(crate) meta: Option<&'a str>,
    pub(crate) next_n: u32,
}

/// The number the first item of a new source gets.
fn first_n(connection: &Connection) -> Result<u32> {
    Ok(meta::get(connection, meta::FIRST_N)?.unwrap_or(0))
}

/// Inserts a source without items and returns its row id.
pub(crate) fn insert(connection: &Connection, source: &NewSource<'_>) -> Result<i64> {
    connection
        .prepare_cached(
            "INSERT INTO sources (kind, name, title, collection, created, updated, meta, next_n) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?
        .execute(params![
            source.kind.as_str(),
            source.name,
            source.title,
            source.collection,
            source.created.as_millis(),
            source.updated.as_millis(),
            source.meta,
            source.next_n
        ])?;
    Ok(connection.last_insert_rowid())
}

fn next_number(n: &mut u32) -> Result<u32> {
    let current = *n;
    *n = current
        .checked_add(1)
        .ok_or_else(|| Error::invalid("source", "has no numbers left for new items"))?;
    Ok(current)
}

struct OldPassage {
    id: i64,
    n: u32,
    position: i64,
}

pub(crate) fn put_document(
    connection: &Connection,
    options: &Options,
    document: &Document,
) -> Result<Stored> {
    check_labels(&document.id, document.collection.as_deref())?;
    let mut redaction = RedactionPass::new(&options.redaction);
    let title = redaction.optional(document.title.as_deref());
    let text = redaction.text(&document.text);
    let meta = meta_text(&redaction.json(&document.meta));
    let passages = passage::split(&text, &options.tuning.passages);

    let existing = find_of_kind(connection, &document.id, SourceKind::Document)?;
    let created = existing.is_none();
    let (source_id, mut next_n, mut old) = match &existing {
        Some(row) => {
            if row.title.as_deref() != title.as_deref() {
                index::set_title(connection, row.id, title.as_deref())?;
            }
            (row.id, row.next_n, load_passages(connection, row.id)?)
        }
        None => {
            let time = document.time.unwrap_or_else(Timestamp::now);
            let first_n = first_n(connection)?;
            let id = insert(
                connection,
                &NewSource {
                    kind: SourceKind::Document,
                    name: &document.id,
                    title: title.as_deref(),
                    collection: document.collection.as_deref(),
                    created: time,
                    updated: time,
                    meta: meta.as_deref(),
                    next_n: first_n,
                },
            )?;
            (id, first_n, HashMap::new())
        }
    };

    // Unchanged passages keep their number, and with it their vector and the observations that point to them.
    let mut placed: Vec<(Passage<'_>, Option<OldPassage>)> = Vec::with_capacity(passages.len());
    for passage in passages {
        let key = (passage.heading.clone(), Cow::Borrowed(passage.text));
        let kept = old.get_mut(&key).and_then(VecDeque::pop_front);
        placed.push((passage, kept));
    }
    let gone: Vec<OldPassage> = old.into_values().flatten().collect();
    let removed = gone.len();
    let mut observations_removed = 0;
    for passage in gone {
        observations_removed +=
            graph::remove_observations(connection, source_id, Some(passage.n))?.observations;
        index::delete(connection, passage.id)?;
    }

    let mut references = Vec::with_capacity(placed.len());
    let (mut added, mut unchanged, mut moved) = (0, 0, false);
    for (position, (passage, kept)) in placed.into_iter().enumerate() {
        let position = position as i64;
        let n = match kept {
            Some(old) => {
                unchanged += 1;
                if old.position != position {
                    moved = true;
                    connection
                        .prepare_cached("UPDATE passages SET position = ?2 WHERE id = ?1")?
                        .execute([old.id, position])?;
                }
                old.n
            }
            None => {
                added += 1;
                let n = next_number(&mut next_n)?;
                index::insert(
                    connection,
                    &NewPassage {
                        source_id,
                        position,
                        n,
                        part: 0,
                        heading: &passage.heading,
                        text: passage.text,
                    },
                )?;
                n
            }
        };
        references.push(SourceKind::Document.item(&document.id, n));
    }

    let (first_time, last_time) = match &existing {
        None => (None, None),
        Some(row) => {
            let same = added == 0
                && removed == 0
                && !moved
                && row.title.as_deref() == title.as_deref()
                && row.collection == document.collection
                && row.meta == meta;
            let updated = match document.time {
                Some(time) => time,
                None if same => row.updated,
                None => Timestamp::now(),
            };
            (Some(row.created.min(updated)), Some(updated))
        }
    };
    connection
        .prepare_cached(
            "UPDATE sources SET collection = ?2, meta = ?3, next_n = ?4, \
             created = coalesce(?5, created), updated = coalesce(?6, updated) WHERE id = ?1",
        )?
        .execute(params![
            source_id,
            document.collection,
            meta,
            next_n,
            first_time.map(Timestamp::as_millis),
            last_time.map(Timestamp::as_millis),
        ])?;

    Ok(Stored {
        source: document.id.clone(),
        created,
        references,
        added,
        unchanged,
        removed,
        observations_removed,
        redacted: redaction.changed,
    })
}

type OldPassages<'a> = HashMap<(String, Cow<'a, str>), VecDeque<OldPassage>>;

fn load_passages<'a>(connection: &Connection, source_id: i64) -> Result<OldPassages<'a>> {
    let mut statement = connection.prepare_cached(
        "SELECT heading, text, id, n, position FROM passages WHERE source_id = ?1 ORDER BY position",
    )?;
    let mut rows = statement.query([source_id])?;
    let mut passages = OldPassages::new();
    while let Some(row) = rows.next()? {
        passages
            .entry((row.get(0)?, Cow::Owned(row.get(1)?)))
            .or_default()
            .push_back(OldPassage {
                id: row.get(2)?,
                n: row.get(3)?,
                position: row.get(4)?,
            });
    }
    Ok(passages)
}

/// What makes two turns at the same time the same turn.
type TurnKey<'a> = (Timestamp, &'a str, Option<&'a str>, Cow<'a, str>);

pub(crate) fn put_turns(
    connection: &Connection,
    options: &Options,
    conversation: &Conversation,
    turns: &[Turn],
) -> Result<Stored> {
    check_labels(&conversation.id, conversation.collection.as_deref())?;
    for turn in turns {
        check_key("role", &turn.role)?;
        turn.author
            .as_deref()
            .map_or(Ok(()), |author| check_key("author", author))?;
    }
    let mut redaction = RedactionPass::new(&options.redaction);
    let title = redaction.optional(conversation.title.as_deref());
    let meta = conversation
        .meta
        .as_ref()
        .map(|meta| meta_text(&redaction.json(meta)));
    let texts: Vec<_> = turns
        .iter()
        .map(|turn| redaction.text(&turn.text))
        .collect();

    let now = Timestamp::now();
    let times = || turns.iter().map(|turn| turn.time.unwrap_or(now));
    let first_time = times().min().unwrap_or(now);
    let last_time = times().max().unwrap_or(now);

    let existing = find_of_kind(connection, &conversation.id, SourceKind::Conversation)?;
    let created = existing.is_none();
    let (source_id, mut next_n) = match &existing {
        Some(row) => {
            if let Some(title) = &title
                && row.title.as_deref() != Some(title)
            {
                index::set_title(connection, row.id, Some(title))?;
            }
            (row.id, row.next_n)
        }
        None => {
            let first_n = first_n(connection)?;
            let source = NewSource {
                kind: SourceKind::Conversation,
                name: &conversation.id,
                title: title.as_deref(),
                collection: conversation.collection.as_deref(),
                created: first_time,
                updated: last_time,
                meta: meta.as_ref().and_then(Option::as_deref),
                next_n: first_n,
            };
            (insert(connection, &source)?, first_n)
        }
    };

    let mut stored = if created {
        HashMap::new()
    } else {
        load_turns_at(connection, source_id, turns)?
    };
    let mut position: i64 = connection
        .prepare_cached("SELECT coalesce(max(position) + 1, 0) FROM passages WHERE source_id = ?1")?
        .query_row([source_id], |row| row.get(0))?;

    let mut references = Vec::with_capacity(turns.len());
    let (mut added, mut unchanged) = (0, 0);
    for (turn, text) in turns.iter().zip(&texts) {
        // Only a turn with a time of its own can be recognised. Without one, `ok` said twice is two turns.
        let known = turn.time.and_then(|time| {
            let key: TurnKey<'_> = (time, &turn.role, turn.author.as_deref(), text.clone());
            stored.get_mut(&key).and_then(VecDeque::pop_front)
        });
        let n = match known {
            Some(n) => {
                unchanged += 1;
                n
            }
            None => {
                added += 1;
                let n = next_number(&mut next_n)?;
                insert_turn(connection, source_id, n, turn, turn.time.unwrap_or(now))?;
                for (part, passage) in (0..).zip(passage::split(text, &options.tuning.passages)) {
                    index::insert(
                        connection,
                        &NewPassage {
                            source_id,
                            position,
                            n,
                            part,
                            heading: &passage.heading,
                            text: passage.text,
                        },
                    )?;
                    position += 1;
                }
                n
            }
        };
        references.push(SourceKind::Conversation.item(&conversation.id, n));
    }

    // An empty call changes no times.
    let (first_time, last_time) = if turns.is_empty() {
        (None, None)
    } else {
        (Some(first_time.as_millis()), Some(last_time.as_millis()))
    };
    connection
        .prepare_cached(
            "UPDATE sources SET next_n = ?2, collection = coalesce(?3, collection), \
             meta = CASE WHEN ?4 THEN ?5 ELSE meta END, \
             created = min(created, coalesce(?6, created)), \
             updated = max(updated, coalesce(?7, updated)) WHERE id = ?1",
        )?
        .execute(params![
            source_id,
            next_n,
            conversation.collection,
            meta.is_some(),
            meta.flatten(),
            first_time,
            last_time,
        ])?;

    Ok(Stored {
        source: conversation.id.clone(),
        created,
        references,
        added,
        unchanged,
        removed: 0,
        observations_removed: 0,
        redacted: redaction.changed,
    })
}

pub(crate) fn insert_turn(
    connection: &Connection,
    source_id: i64,
    n: u32,
    turn: &Turn,
    time: Timestamp,
) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO turns (source_id, n, role, author, time) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![
            source_id,
            n,
            turn.role,
            turn.author,
            time.as_millis()
        ])?;
    Ok(())
}

/// The stored turns that share a time with one of `turns`, with their numbers in order.
fn load_turns_at<'a>(
    connection: &Connection,
    source_id: i64,
    turns: &'a [Turn],
) -> Result<HashMap<TurnKey<'a>, VecDeque<u32>>> {
    let mut by_time: HashMap<Timestamp, Vec<&Turn>> = HashMap::new();
    for turn in turns {
        if let Some(time) = turn.time {
            by_time.entry(time).or_default().push(turn);
        }
    }
    let mut stored: HashMap<TurnKey<'a>, VecDeque<u32>> = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT n, role, author FROM turns WHERE source_id = ?1 AND time = ?2 ORDER BY n",
    )?;
    for (time, candidates) in by_time {
        let mut rows = statement.query(params![source_id, time.as_millis()])?;
        while let Some(row) = rows.next()? {
            let n: u32 = row.get(0)?;
            let role: String = row.get(1)?;
            let author: Option<String> = row.get(2)?;
            // Borrowing role and author from the caller's turn keeps the key cheap to look up.
            let Some(turn) = candidates
                .iter()
                .find(|turn| turn.role == role && turn.author == author)
            else {
                continue;
            };
            let text = item_text(connection, source_id, n)?;
            stored
                .entry((time, &turn.role, turn.author.as_deref(), Cow::Owned(text)))
                .or_default()
                .push_back(n);
        }
    }
    Ok(stored)
}

/// The row id of the source and the number of an existing passage or turn.
pub(crate) fn resolve(connection: &Connection, reference: &Reference) -> Result<(i64, u32)> {
    let (id, n, kind) = match reference {
        Reference::Document { source, n } => (source, *n, SourceKind::Document),
        Reference::Turn { source, n } => (source, *n, SourceKind::Conversation),
        Reference::Entity { .. } => {
            return Err(Error::invalid(
                "reference",
                format!("{reference} is not a passage or a turn"),
            ));
        }
    };
    connection
        .prepare_cached(
            "SELECT s.id FROM sources s JOIN passages p ON p.source_id = s.id \
             WHERE s.name = ?1 AND s.kind = ?2 AND p.n = ?3 AND p.part = 0",
        )?
        .query_row(params![id, kind.as_str(), n], |row| row.get(0))
        .optional()?
        .map(|source| (source, n))
        .ok_or_else(|| Error::missing(reference))
}

/// The full text of a passage of a document or of a turn.
pub(crate) fn item_text(connection: &Connection, source_id: i64, n: u32) -> Result<String> {
    let mut statement = connection.prepare_cached(
        "SELECT text FROM passages WHERE source_id = ?1 AND n = ?2 ORDER BY part",
    )?;
    let mut rows = statement.query(params![source_id, n])?;
    let mut text = String::new();
    while let Some(row) = rows.next()? {
        text.push_str(row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?);
    }
    Ok(text)
}

pub(crate) fn delete(connection: &Connection, id: &str) -> Result<Deleted> {
    let source = find(connection, id)?.ok_or_else(|| Error::NotFound(id.to_owned()))?;
    let graph::RemovedFacts {
        observations,
        entities,
    } = graph::remove_observations(connection, source.id, None)?;

    let passages: Vec<i64> = connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1")?
        .query_map([source.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut vectors = 0;
    for passage in &passages {
        vectors += usize::from(index::delete(connection, *passage)?);
    }
    let turns = connection
        .prepare_cached("DELETE FROM turns WHERE source_id = ?1")?
        .execute([source.id])?;
    connection
        .prepare_cached("DELETE FROM sources WHERE id = ?1")?
        .execute([source.id])?;
    let first_n = meta::count(connection, meta::FIRST_N)?;
    meta::set(
        connection,
        meta::FIRST_N,
        first_n.max(i64::from(source.next_n)),
    )?;

    Ok(Deleted {
        passages: match source.kind {
            SourceKind::Document => passages.len(),
            SourceKind::Conversation => 0,
        },
        turns,
        vectors,
        observations,
        entities,
        purged: false,
    })
}

pub(crate) fn info(connection: &Connection, id: &str) -> Result<SourceInfo> {
    let row = find(connection, id)?.ok_or_else(|| Error::NotFound(id.to_owned()))?;
    row.into_info(id.to_owned())
}

impl SourceRow {
    fn into_info(self, id: String) -> Result<SourceInfo> {
        Ok(SourceInfo {
            id,
            kind: self.kind,
            title: self.title,
            collection: self.collection,
            created: self.created,
            updated: self.updated,
            meta: parse_meta(self.meta)?,
        })
    }
}

/// Sources that pass the filter, most recently updated first.
pub(crate) fn list(
    connection: &Connection,
    filter: &Filter,
    limit: usize,
) -> Result<Vec<SourceInfo>> {
    let mut statement = connection
        .prepare_cached("SELECT name, updated FROM sources ORDER BY updated DESC, id DESC")?;
    let mut rows = statement.query([])?;
    let mut found = Vec::new();
    while found.len() < limit
        && let Some(row) = rows.next()?
    {
        if !filter.allows_time(timestamp(row, 1)?) {
            continue;
        }
        let source = info(connection, &row.get::<_, String>(0)?)?;
        let kind = match source.kind {
            SourceKind::Document => ItemKind::Document,
            SourceKind::Conversation => ItemKind::Turn,
        };
        if filter.allows_kind(kind)
            && filter.allows_source(&source.id, source.collection.as_deref())
        {
            found.push(source);
        }
    }
    Ok(found)
}
