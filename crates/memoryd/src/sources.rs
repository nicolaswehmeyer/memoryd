//! Writing documents, and listing, filtering and deleting documents and conversations.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde_json::Value;

use crate::db::index::{self, NewPassage, Removed};
use crate::db::meta;
use crate::model::{check_key, check_text};
use crate::passage::{self, Passage};
use crate::redact::{Redaction, RedactionPass};
use crate::{
    CollectionInfo, Deleted, Document, Error, Filter, ItemKind, PassageSizes, Reference, Result,
    SourceInfo, SourceKind, Stored, Timestamp, conversations, graph, hints, vectors,
};

/// The row of a source as far as writing needs it.
pub(crate) struct SourceRow {
    pub(crate) id: i64,
    pub(crate) kind: SourceKind,
    pub(crate) title: Option<String>,
    pub(crate) collection: Option<String>,
    created: Timestamp,
    updated: Timestamp,
    pub(crate) meta: Option<String>,
    pub(crate) next_n: u32,
}

pub(crate) fn find(connection: &Connection, name: &str) -> Result<Option<SourceRow>> {
    let row = connection
        .prepare_cached(
            "SELECT id, kind, title, collection, created, updated, metadata, next_n \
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

pub(crate) fn meta_text(field: &'static str, meta: &Value) -> Result<Option<String>> {
    let text = (!meta.is_null()).then(|| meta.to_string());
    check_optional_text(field, text.as_deref())?;
    Ok(text)
}

pub(crate) fn check_optional_text(field: &'static str, text: Option<&str>) -> Result<()> {
    text.map_or(Ok(()), |text| check_text(field, text))
}

fn check_optional_key(field: &'static str, key: Option<&str>) -> Result<()> {
    key.map_or(Ok(()), |key| check_key(field, key))
}

pub(crate) fn find_of_kind(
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
pub(crate) fn first_n(connection: &Connection) -> Result<u32> {
    Ok(meta::get(connection, meta::FIRST_N)?.unwrap_or(0))
}

/// Inserts a source without items and returns its row id.
pub(crate) fn insert(connection: &Connection, source: &NewSource<'_>) -> Result<i64> {
    connection
        .prepare_cached(
            "INSERT INTO sources (kind, name, title, collection, created, updated, metadata, next_n) \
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

pub(crate) fn next_number(n: &mut u32) -> Result<u32> {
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

/// A document that was checked and redacted, which needs no transaction.
pub(crate) struct CheckedDocument<'a> {
    document: &'a Document,
    title: Option<Cow<'a, str>>,
    text: Cow<'a, str>,
    meta: Option<String>,
    redacted: usize,
}

impl<'a> CheckedDocument<'a> {
    pub(crate) fn new(redaction: &Redaction, document: &'a Document) -> Result<Self> {
        check_key("document.id", &document.id)?;
        check_optional_key("document.collection", document.collection.as_deref())?;
        let mut redaction = RedactionPass::new(redaction);
        let title = redaction.optional(document.title.as_deref())?;
        let text = redaction.text(&document.text)?;
        let meta = redaction.json(&document.metadata)?;
        check_optional_text("document.title", title.as_deref())?;
        check_text("document.text", &text)?;
        Ok(Self {
            document,
            title,
            text,
            meta: meta_text("document.metadata", &meta)?,
            redacted: redaction.changed,
        })
    }

    pub(crate) fn passages(&self, sizes: &PassageSizes) -> Vec<Passage<'_>> {
        passage::split(&self.text, sizes)
    }
}

pub(crate) fn put_document(
    connection: &Connection,
    checked: &CheckedDocument<'_>,
    passages: &[Passage<'_>],
) -> Result<Stored> {
    let CheckedDocument {
        document,
        title,
        meta,
        redacted,
        ..
    } = checked;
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
    let mut placed: Vec<(&Passage<'_>, Option<OldPassage>)> = Vec::with_capacity(passages.len());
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

    vectors::forget_model_if_unused(connection)?;

    let mut metadata_changed = false;
    let (first_time, last_time) = match &existing {
        None => (None, None),
        Some(row) => {
            let relabelled = row.title.as_deref() != title.as_deref()
                || row.collection != document.collection
                || row.meta != *meta;
            let same = added == 0 && removed == 0 && !moved && !relabelled;
            metadata_changed = relabelled || document.time.is_some_and(|time| time != row.updated);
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
            "UPDATE sources SET collection = ?2, metadata = ?3, next_n = ?4, \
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
        changed: 0,
        unchanged,
        removed,
        observations_removed,
        metadata_changed,
        redacted: *redacted,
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
    let source = find(connection, id)?.ok_or_else(|| Error::missing_source(id))?;
    let graph::RemovedFacts {
        observations,
        entities,
    } = graph::remove_observations(connection, source.id, None)?;

    let passages: Vec<i64> = connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1")?
        .query_map([source.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut removed = Removed::default();
    for passage in &passages {
        removed += index::delete(connection, *passage)?;
    }
    removed.hints += hints::delete_of_source(connection, source.id)?;
    vectors::forget_model_if_unused(connection)?;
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
        passages: passages.len(),
        turns,
        vectors: removed.vectors,
        hints: removed.hints,
        observations,
        entities,
        purged: false,
    })
}

pub(crate) fn delete_turn(connection: &Connection, reference: &Reference) -> Result<Deleted> {
    if !matches!(reference, Reference::Turn { .. }) {
        let reason = format!("{reference} is not a turn");
        return Err(Error::invalid("reference", reason));
    }
    let (source, n) = resolve(connection, reference)?;
    let turn = conversations::delete_turn(connection, source, n)?;
    Ok(Deleted {
        passages: turn.passages,
        turns: 1,
        vectors: turn.removed.vectors,
        hints: turn.removed.hints,
        observations: turn.observations,
        entities: turn.entities,
        purged: false,
    })
}

pub(crate) fn info(connection: &Connection, id: &str) -> Result<SourceInfo> {
    let row = find(connection, id)?.ok_or_else(|| Error::missing_source(id))?;
    row.into_info(id.to_owned())
}

/// The row id and the description of a source that has to be of this kind.
pub(crate) fn info_of_kind(
    connection: &Connection,
    id: &str,
    kind: SourceKind,
) -> Result<(i64, SourceInfo)> {
    let row = find_of_kind(connection, id, kind)?.ok_or_else(|| Error::missing_source(id))?;
    Ok((row.id, row.into_info(id.to_owned())?))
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
            metadata: parse_meta(self.meta)?,
        })
    }
}

/// Conditions on rows of `sources` for the kinds and collections of a filter, with their parameters.
fn conditions(filter: &Filter) -> (Vec<String>, Vec<SqlValue>) {
    let mut conditions = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    match (
        filter.allows_kind(ItemKind::Document),
        filter.allows_kind(ItemKind::Turn),
    ) {
        (true, true) => {}
        (true, false) => conditions.push("kind = 'document'".to_owned()),
        (false, true) => conditions.push("kind = 'conversation'".to_owned()),
        (false, false) => conditions.push("FALSE".to_owned()),
    }
    let mut labels = Vec::new();
    if !filter.collections.is_empty() {
        labels.push("collection IN (SELECT value FROM json_each(?))");
        values.push(json_list(&filter.collections).into());
    }
    for prefix in &filter.collection_prefixes {
        labels.push(BELOW);
        values.extend(below(prefix));
    }
    if !labels.is_empty() {
        conditions.push(format!("({})", labels.join(" OR ")));
    }
    (conditions, values)
}

/// A collection and those below it: two ranges, so that the index finds them.
const BELOW: &str = "collection = ? OR (collection >= ? AND collection < ?)";

/// The parameters of [`BELOW`]. `0` is the character after `/`.
fn below(prefix: &str) -> [SqlValue; 3] {
    let prefix = prefix.trim_end_matches('/');
    [
        prefix.to_owned().into(),
        format!("{prefix}/").into(),
        format!("{prefix}0").into(),
    ]
}

fn json_list(items: &[String]) -> String {
    items
        .iter()
        .map(String::as_str)
        .collect::<Value>()
        .to_string()
}

/// The collections of the sources that pass the filter.
pub(crate) fn collections(connection: &Connection, filter: &Filter) -> Result<Vec<CollectionInfo>> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    if *filter == Filter::default() {
        let mut statement = connection.prepare_cached(
            "SELECT collection, count(*) FROM sources WHERE collection IS NOT NULL GROUP BY collection",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, u32>(1)?)))?;
        for row in rows {
            let (collection, sources) = row?;
            found.insert(collection, sources as usize);
        }
    } else {
        for collection in list(connection, filter, &[], usize::MAX)?
            .into_iter()
            .filter_map(|source| source.collection)
        {
            *found.entry(collection).or_default() += 1;
        }
    }
    let info = |(name, sources)| CollectionInfo { name, sources };
    Ok(found.into_iter().map(info).collect())
}

/// Sources that pass the filter, most recently updated first. With `within` only those in one of these collections or
/// below it.
pub(crate) fn list(
    connection: &Connection,
    filter: &Filter,
    within: &[String],
    limit: usize,
) -> Result<Vec<SourceInfo>> {
    let (mut conditions, mut values) = conditions(filter);
    if !within.is_empty() {
        let mut labels = Vec::new();
        for prefix in within {
            labels.push(BELOW);
            values.extend(below(prefix));
        }
        conditions.push(format!("({})", labels.join(" OR ")));
    }
    if let Some(after) = filter.after {
        conditions.push("updated >= ?".to_owned());
        values.push(after.as_millis().into());
    }
    if let Some(before) = filter.before {
        conditions.push("updated < ?".to_owned());
        values.push(before.as_millis().into());
    }
    if !filter.exclude_sources.is_empty() {
        conditions.push("name NOT IN (SELECT value FROM json_each(?))".to_owned());
        values.push(json_list(&filter.exclude_sources).into());
    }
    let mut statement = connection.prepare_cached(&format!(
        "SELECT kind, name, title, collection, created, updated, metadata FROM sources {} \
         ORDER BY updated DESC, id DESC",
        where_clause(&conditions)
    ))?;
    let mut rows = statement.query(params_from_iter(values))?;
    let mut found = Vec::new();
    // Read row by row, so nothing behind the limit is looked at.
    while found.len() < limit
        && let Some(row) = rows.next()?
    {
        let metadata = parse_meta(row.get(6)?)?;
        if !filter.allows_metadata(&metadata, &Value::Null) {
            continue;
        }
        found.push(SourceInfo {
            id: row.get(1)?,
            kind: SourceKind::parse(row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?)?,
            title: row.get(2)?,
            collection: row.get(3)?,
            created: timestamp(row, 4)?,
            updated: timestamp(row, 5)?,
            metadata,
        });
    }
    Ok(found)
}

fn where_clause(conditions: &[String]) -> String {
    if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    }
}

fn has_turns_with_metadata(connection: &Connection, source: i64) -> Result<bool> {
    Ok(connection
        .prepare_cached("SELECT 1 FROM turns WHERE source_id = ?1 AND metadata IS NOT NULL")?
        .exists([source])?)
}

/// The passages a filter lets through, worked out once for a search.
#[derive(Default)]
pub(crate) struct Scope {
    /// Sources of which every passage passes; `None` for all sources.
    sources: Option<HashSet<i64>>,
    /// Passages of conversations that lie only partly between the times of the filter.
    passages: HashSet<i64>,
    excluded: HashSet<i64>,
}

impl Scope {
    pub(crate) fn resolve(connection: &Connection, filter: &Filter) -> Result<Self> {
        let mut scope = Self::default();
        let mut statement = connection.prepare_cached("SELECT id FROM sources WHERE name = ?1")?;
        for name in &filter.exclude_sources {
            let id = statement.query_row([name], |row| row.get(0)).optional()?;
            scope.excluded.extend::<Option<i64>>(id);
        }
        let (conditions, values) = conditions(filter);
        if conditions.is_empty()
            && filter.after.is_none()
            && filter.before.is_none()
            && filter.metadata.is_empty()
        {
            return Ok(scope);
        }

        // Reading it takes the index out of the search, so it is left alone unless somebody asks.
        let by_metadata = !filter.metadata.is_empty();
        let metadata = if by_metadata { "metadata" } else { "NULL" };
        let mut statement = connection.prepare_cached(&format!(
            "SELECT id, kind = 'conversation', created, updated, {metadata} FROM sources {}",
            where_clause(&conditions)
        ))?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut sources = HashSet::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if scope.excluded.contains(&id) {
                continue;
            }
            let (created, updated) = (timestamp(row, 2)?, timestamp(row, 3)?);
            let metadata = parse_meta(row.get(4)?)?;
            let is_allowed = filter.allows_metadata(&metadata, &Value::Null);
            let is_conversation: bool = row.get(1)?;
            if !is_conversation {
                if is_allowed && filter.allows_time(updated) {
                    sources.insert(id);
                }
                continue;
            }
            if by_metadata && has_turns_with_metadata(connection, id)? {
                scope.add_turns(connection, id, filter, &metadata)?;
                continue;
            }
            if !is_allowed {
                continue;
            }
            // Every turn lies between the two times.
            if filter.allows_time(created) && filter.allows_time(updated) {
                sources.insert(id);
            } else if filter.after.is_none_or(|after| updated >= after)
                && filter.before.is_none_or(|before| created < before)
            {
                scope.add_turns(connection, id, filter, &metadata)?;
            }
        }
        scope.sources = Some(sources);
        Ok(scope)
    }

    fn add_turns(
        &mut self,
        connection: &Connection,
        source: i64,
        filter: &Filter,
        metadata: &Value,
    ) -> Result<()> {
        let mut statement = connection.prepare_cached(
            "SELECT p.id, t.metadata FROM turns t INDEXED BY turns_by_time \
             JOIN passages p ON p.source_id = t.source_id AND p.n = t.n \
             WHERE t.source_id = ?1 AND t.time >= ?2 AND t.time < ?3",
        )?;
        let after = filter.after.map_or(i64::MIN, Timestamp::as_millis);
        let before = filter.before.map_or(i64::MAX, Timestamp::as_millis);
        let mut rows = statement.query([source, after, before])?;
        while let Some(row) = rows.next()? {
            if filter.metadata.is_empty()
                || filter.allows_metadata(metadata, &parse_meta(row.get(1)?)?)
            {
                self.passages.insert(row.get(0)?);
            }
        }
        Ok(())
    }

    /// Whether there is nothing it keeps out.
    pub(crate) fn is_everything(&self) -> bool {
        self.sources.is_none() && self.excluded.is_empty()
    }

    pub(crate) fn allows(&self, source: i64, passage: i64) -> bool {
        match &self.sources {
            None => !self.excluded.contains(&source),
            Some(sources) => sources.contains(&source) || self.passages.contains(&passage),
        }
    }
}
