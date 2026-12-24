use std::cmp::Ordering;
use std::collections::HashMap;

use rusqlite::{Connection, Row, params};
use serde_json::{Map, Value};

use super::edges::{self, Summary, fade, members, root};
use super::types::{Edge, EntityInfo, HistoryEntry, NeighborQuery, Object, Observation, Origin};
use super::write::require;
use crate::sources::{parse_meta, timestamp};
use crate::text::normalize_name;
use crate::{Filter, Result, SourceKind, Timestamp};

/// An edge with row ids, as of a point in time.
pub(crate) struct EdgeRow {
    pub(crate) id: i64,
    subject: i64,
    pub(crate) relation: String,
    object: Option<i64>,
    object_value: Option<String>,
    summary: Summary,
    valid_to: Option<Timestamp>,
}

pub(crate) fn entity(connection: &Connection, key: &str) -> Result<EntityInfo> {
    let id = root(connection, require(connection, key)?)?;
    entity_info(connection, id)
}

/// `id` must be the root of its merged entities.
pub(crate) fn entity_info(connection: &Connection, id: i64) -> Result<EntityInfo> {
    let mut info = EntityInfo {
        id: String::new(),
        kind: None,
        name: String::new(),
        aliases: Vec::new(),
        attrs: Value::Null,
        merged: Vec::new(),
    };
    let mut seen: Vec<String> = Vec::new();
    for member in members(connection, id)? {
        let (key, kind, attrs): (String, Option<String>, Option<String>) = connection
            .prepare_cached("SELECT key, kind, attrs FROM entities WHERE id = ?1")?
            .query_row([member], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        let attrs = parse_meta(attrs)?;
        if member == id {
            info.id = key;
            info.attrs = attrs;
        } else {
            info.merged.push(key);
            fill_attrs(&mut info.attrs, attrs);
        }
        info.kind = info.kind.or(kind);

        let mut statement = connection.prepare_cached(
            "SELECT name, normalized FROM names WHERE entity_id = ?1 ORDER BY position",
        )?;
        let mut rows = statement.query([member])?;
        while let Some(row) = rows.next()? {
            let normalized: String = row.get(1)?;
            // An alias without letters has no normal form and cannot be a duplicate by it.
            if !normalized.is_empty() && seen.contains(&normalized) {
                continue;
            }
            seen.push(normalized);
            if info.name.is_empty() {
                info.name = row.get(0)?;
            } else {
                info.aliases.push(row.get(0)?);
            }
        }
    }
    Ok(info)
}

/// Adds the keys that are missing.
fn fill_attrs(attrs: &mut Value, more: Value) {
    if attrs.is_null() {
        *attrs = more;
    } else if let (Value::Object(attrs), Value::Object(more)) = (attrs, more) {
        let mut merged: Map<String, Value> = more;
        merged.append(attrs);
        *attrs = merged;
    }
}

/// Entities by name: exact matches first, then names that start with the query, then names with a word that does.
pub(crate) fn find_entities(
    connection: &Connection,
    query: &str,
    limit: usize,
) -> Result<Vec<EntityInfo>> {
    let query = normalize_name(query);
    if query.is_empty() {
        return Ok(Vec::new());
    }
    // Entities with the first word come from the index. The condition on the whole name checks the other words.
    let mut statement = connection.prepare_cached(
        "SELECT entity_id, \
                min(CASE WHEN normalized = ?1 THEN 0 WHEN instr(normalized, ?1) = 1 THEN 1 ELSE 2 END) \
                    AS distance, \
                min(length(normalized)) AS size \
         FROM names \
         WHERE entity_id IN (SELECT entity_id FROM name_words WHERE word >= ?2 AND word < ?3) \
           AND instr(' ' || normalized, ' ' || ?1) > 0 \
         GROUP BY entity_id ORDER BY distance, size, entity_id",
    )?;
    // Every word that starts with the first one sorts below it followed by the highest character.
    let first = query.split(' ').next().unwrap_or_default();
    let mut rows = statement.query(params![query, first, format!("{first}{}", char::MAX)])?;
    let mut roots: Vec<i64> = Vec::new();
    while roots.len() < limit
        && let Some(row) = rows.next()?
    {
        let id = root(connection, row.get(0)?)?;
        if !roots.contains(&id) {
            roots.push(id);
        }
    }
    roots
        .into_iter()
        .map(|id| entity_info(connection, id))
        .collect()
}

/// Entities that are not merged into another one by id, starting behind `after`.
pub(crate) fn list(
    connection: &Connection,
    after: Option<&str>,
    limit: usize,
) -> Result<Vec<EntityInfo>> {
    let mut statement = connection.prepare_cached(
        "SELECT id FROM entities WHERE key > ?1 AND merged_into IS NULL ORDER BY key LIMIT ?2",
    )?;
    let ids = statement
        .query_map(
            params![
                after.unwrap_or_default(),
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    ids.into_iter()
        .map(|id| entity_info(connection, id))
        .collect()
}

pub(crate) fn neighbors(
    connection: &Connection,
    key: &str,
    query: &NeighborQuery,
) -> Result<Vec<Edge>> {
    let entity = root(connection, require(connection, key)?)?;
    let at = query.at.unwrap_or_else(Timestamp::now);
    let mut rows = strongest(connection, entity, query.relation.as_deref(), at)?;
    rows.truncate(query.limit);
    rows.into_iter()
        .map(|row| row.resolve(connection))
        .collect()
}

/// The edges of an entity in either direction that hold at a time, by their weight at that time.
pub(crate) fn strongest(
    connection: &Connection,
    entity: i64,
    relation: Option<&str>,
    at: Timestamp,
) -> Result<Vec<EdgeRow>> {
    // `OR` over two indexes; an edge from an entity to itself comes once.
    let mut statement = connection.prepare_cached(
        "SELECT e.id, e.subject_id, e.relation, e.object_id, e.object_value, e.count, e.weight, \
                e.valid_from, e.last_seen, e.valid_to \
         FROM edges e WHERE (e.subject_id = ?1 OR e.object_id = ?1) AND e.valid_from <= ?2 \
         AND (e.valid_to IS NULL OR e.valid_to > ?2) AND (?3 IS NULL OR e.relation = ?3)",
    )?;
    let mut rows = statement.query(params![entity, at.as_millis(), relation])?;
    let mut half_lives: HashMap<String, Option<f64>> = HashMap::new();
    let mut edges = Vec::new();
    while let Some(row) = rows.next()? {
        let edge = read_edge(row)?;
        let half_life = match half_lives.get(&edge.relation) {
            Some(half_life) => *half_life,
            None => {
                let half_life = edges::spec(connection, &edge.relation)?.half_life_days;
                half_lives.insert(edge.relation.clone(), half_life);
                half_life
            }
        };
        edges.push(edge.at_time(connection, at, half_life)?);
    }
    edges.sort_by(|a, b| {
        b.summary
            .weight
            .partial_cmp(&a.summary.weight)
            .unwrap_or(Ordering::Equal)
            .then(b.summary.last_seen.cmp(&a.summary.last_seen))
            .then(a.id.cmp(&b.id))
    });
    Ok(edges)
}

fn read_edge(row: &Row<'_>) -> rusqlite::Result<EdgeRow> {
    Ok(EdgeRow {
        id: row.get(0)?,
        subject: row.get(1)?,
        relation: row.get(2)?,
        object: row.get(3)?,
        object_value: row.get(4)?,
        summary: Summary {
            count: row.get(5)?,
            weight: row.get(6)?,
            valid_from: timestamp(row, 7)?,
            last_seen: timestamp(row, 8)?,
        },
        valid_to: row
            .get::<_, Option<i64>>(9)?
            .map(|_| timestamp(row, 9))
            .transpose()?,
    })
}

impl EdgeRow {
    /// The entity at the end that is not `entity`; `None` when the object is a literal.
    pub(crate) fn other_end(&self, entity: i64) -> Option<i64> {
        if self.subject == entity {
            self.object
        } else {
            Some(self.subject)
        }
    }

    /// The name of the entity at the other end, or the literal.
    pub(crate) fn other_name(&self, connection: &Connection, entity: i64) -> Result<String> {
        match self.other_end(entity) {
            Some(other) => Ok(key_and_name(connection, other)?.1),
            None => Ok(self.object_value.clone().unwrap_or_default()),
        }
    }

    /// Count and weight at a time within the validity of the edge.
    fn at_time(
        mut self,
        connection: &Connection,
        at: Timestamp,
        half_life: Option<f64>,
    ) -> Result<Self> {
        if self.summary.last_seen > at {
            let mut statement = connection.prepare_cached(
                "SELECT at, weight FROM observations WHERE edge_id = ?1 AND at <= ?2 ORDER BY at, id",
            )?;
            let known = statement
                .query_map(params![self.id, at.as_millis()], |row| {
                    Ok((timestamp(row, 0)?, row.get(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if let Some(summary) = Summary::of(known, half_life) {
                self.summary = summary;
            }
        }
        self.summary.weight = fade(self.summary.weight, self.summary.last_seen, at, half_life);
        Ok(self)
    }

    /// Looks up ids and names.
    pub(crate) fn resolve(self, connection: &Connection) -> Result<Edge> {
        let (subject, subject_name) = key_and_name(connection, self.subject)?;
        let (object, object_name) = match (self.object, self.object_value) {
            (Some(entity), _) => {
                let (key, name) = key_and_name(connection, entity)?;
                (Object::Entity(key), Some(name))
            }
            (None, value) => (Object::Value(value.unwrap_or_default()), None),
        };
        Ok(Edge {
            subject,
            subject_name,
            relation: self.relation,
            object,
            object_name,
            count: self.summary.count.unsigned_abs(),
            weight: self.summary.weight,
            valid_from: self.summary.valid_from,
            last_seen: self.summary.last_seen,
            valid_to: self.valid_to,
        })
    }
}

pub(super) fn key_and_name(connection: &Connection, entity: i64) -> Result<(String, String)> {
    Ok(connection
        .prepare_cached(
            "SELECT e.key, n.name FROM entities e JOIN names n ON n.entity_id = e.id AND n.position = 0 \
             WHERE e.id = ?1",
        )?
        .query_row([entity], |row| Ok((row.get(0)?, row.get(1)?)))?)
}

pub(crate) fn history(
    connection: &Connection,
    subject: &str,
    relation: &str,
) -> Result<Vec<HistoryEntry>> {
    let entity = root(connection, require(connection, subject)?)?;
    let now = Timestamp::now();
    let mut statement = connection.prepare_cached(
        "SELECT id, subject_id, relation, object_id, object_value, count, weight, valid_from, last_seen, \
                valid_to \
         FROM edges WHERE subject_id = ?1 AND relation = ?2 ORDER BY valid_from, id",
    )?;
    let rows = statement
        .query_map(params![entity, relation], read_edge)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let half_life = edges::spec(connection, relation)?.half_life_days;
    rows.into_iter()
        .map(|mut row| {
            // The history is complete, so an observation dated in the future counts with its full weight.
            let seen = row.summary.last_seen;
            row.summary.weight = fade(row.summary.weight, seen, now.max(seen), half_life);
            let observations = observations(connection, row.id)?;
            Ok(HistoryEntry {
                edge: row.resolve(connection)?,
                observations,
            })
        })
        .collect()
}

fn observations(connection: &Connection, edge: i64) -> Result<Vec<Observation>> {
    let mut statement = connection
        .prepare_cached("SELECT id FROM observations WHERE edge_id = ?1 ORDER BY at, id")?;
    let ids = statement
        .query_map([edge], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    ids.into_iter()
        .map(|id| observation(connection, id))
        .collect()
}

/// One observation as the caller made it.
pub(crate) fn observation(connection: &Connection, id: i64) -> Result<Observation> {
    type SourceColumns = (Option<String>, Option<String>, Option<u32>);
    let (mut observation, source): (Observation, SourceColumns) = connection
        .prepare_cached(
            "SELECT subject.key, o.relation, object.key, o.object_value, o.at, o.weight, s.name, s.kind, o.n \
             FROM observations o JOIN entities subject ON subject.id = o.subject_id \
             LEFT JOIN entities object ON object.id = o.object_id \
             LEFT JOIN sources s ON s.id = o.source_id WHERE o.id = ?1",
        )?
        .query_row([id], |row| {
            let object = match row.get(2)? {
                Some(key) => Object::Entity(key),
                None => Object::Value(row.get(3)?),
            };
            Ok((
                Observation {
                    subject: row.get(0)?,
                    relation: row.get(1)?,
                    object,
                    at: Some(timestamp(row, 4)?),
                    weight: row.get(5)?,
                    source: None,
                },
                (row.get(6)?, row.get(7)?, row.get(8)?),
            ))
        })?;
    observation.source = match source {
        (Some(name), Some(kind), Some(n)) => {
            Some(Origin::Item(SourceKind::parse(&kind)?.item(&name, n)))
        }
        (Some(name), _, None) => Some(Origin::Source(name)),
        _ => None,
    };
    Ok(observation)
}

/// Where the latest observation of an edge that passes the filter was found.
pub(crate) struct Evidence {
    /// Row id of the source and number of the item.
    pub(crate) item: Option<(i64, u32)>,
}

/// `None` when no observation up to `at` passes the filter.
pub(crate) fn evidence(
    connection: &Connection,
    edge: i64,
    at: Timestamp,
    filter: &Filter,
) -> Result<Option<Evidence>> {
    let mut statement = connection.prepare_cached(
        "SELECT o.at, o.source_id, o.n, s.name, s.collection, s.metadata, t.metadata \
         FROM observations o LEFT JOIN sources s ON s.id = o.source_id \
         LEFT JOIN turns t ON t.source_id = o.source_id AND t.n = o.n \
         WHERE o.edge_id = ?1 AND o.at <= ?2 ORDER BY o.at DESC, o.id DESC",
    )?;
    let mut rows = statement.query(params![edge, at.as_millis()])?;
    let mut found = None;
    while let Some(row) = rows.next()? {
        let name: Option<String> = row.get(3)?;
        let collection: Option<String> = row.get(4)?;
        if !filter.allows_time(timestamp(row, 0)?)
            || !filter.allows_source(name.as_deref().unwrap_or(""), collection.as_deref())
        {
            continue;
        }
        if !filter.metadata.is_empty()
            && !filter.allows_metadata(&parse_meta(row.get(5)?)?, &parse_meta(row.get(6)?)?)
        {
            continue;
        }
        let source: Option<i64> = row.get(1)?;
        let item = source.zip(row.get(2)?);
        if item.is_some() {
            return Ok(Some(Evidence { item }));
        }
        found = Some(Evidence { item: None });
    }
    Ok(found)
}
