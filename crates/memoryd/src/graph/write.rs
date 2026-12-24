use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use super::edges::{self, Group, ObjectKey, members, root};
use super::types::{Entity, Object, Observation, Observed, Origin, RelationKind, RelationSpec};
use crate::model::{check_key, check_text};
use crate::redact::{Redaction, RedactionPass};
use crate::sources::{self, meta_text};
use crate::text::normalize_name;
use crate::{Deleted, Error, Missing, Reference, Result, Timestamp};

pub(super) fn find(connection: &Connection, key: &str) -> Result<Option<i64>> {
    let id = connection
        .prepare_cached("SELECT id FROM entities WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    Ok(id)
}

pub(super) fn require(connection: &Connection, key: &str) -> Result<i64> {
    find(connection, key)?.ok_or_else(|| Error::missing(&Reference::Entity { id: key.to_owned() }))
}

/// An entity that was checked and redacted, which needs no transaction.
pub(crate) struct CheckedEntity<'a> {
    entity: &'a Entity,
    /// Its name and its aliases.
    names: Vec<Cow<'a, str>>,
    attrs: Option<String>,
}

impl<'a> CheckedEntity<'a> {
    pub(crate) fn new(redaction: &Redaction, entity: &'a Entity) -> Result<Self> {
        check_key("entity.id", &entity.id)?;
        if let Some(kind) = &entity.kind {
            check_key("entity.kind", kind)?;
        }
        let mut redaction = RedactionPass::new(redaction);
        let mut names = vec![redaction.text(&entity.name)?];
        check_key("entity.name", &names[0])?;
        for alias in &entity.aliases {
            let alias = redaction.text(alias)?;
            check_key("entity.aliases", &alias)?;
            names.push(alias);
        }
        let attrs = meta_text("entity.attrs", &redaction.json(&entity.attrs)?)?;
        Ok(Self {
            entity,
            names,
            attrs,
        })
    }
}

pub(crate) fn put_entity(
    connection: &Connection,
    checked: &CheckedEntity<'_>,
    declared: bool,
) -> Result<()> {
    let CheckedEntity {
        entity,
        names,
        attrs,
    } = checked;
    connection
        .prepare_cached(
            "INSERT INTO entities (key, kind, attrs, declared) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (key) DO UPDATE SET kind = ?2, attrs = ?3, declared = ?4",
        )?
        .execute(params![entity.id, entity.kind, attrs, declared])?;
    let id = require(connection, &entity.id)?;
    connection
        .prepare_cached("DELETE FROM names WHERE entity_id = ?1")?
        .execute([id])?;
    connection
        .prepare_cached("DELETE FROM name_words WHERE entity_id = ?1")?
        .execute([id])?;
    for (position, name) in (0..).zip(names) {
        insert_name(connection, id, position, name)?;
    }
    Ok(())
}

fn insert_name(connection: &Connection, entity: i64, position: i64, name: &str) -> Result<()> {
    let normalized = normalize_name(name);
    connection
        .prepare_cached(
            "INSERT INTO names (entity_id, position, name, normalized) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![entity, position, name, normalized])?;
    let mut statement = connection
        .prepare_cached("INSERT OR IGNORE INTO name_words (entity_id, word) VALUES (?1, ?2)")?;
    for word in normalized.split_whitespace() {
        statement.execute(params![entity, word])?;
    }
    Ok(())
}

fn find_or_create(connection: &Connection, key: &str, created: &mut Vec<String>) -> Result<i64> {
    if let Some(id) = find(connection, key)? {
        return Ok(id);
    }
    connection
        .prepare_cached("INSERT INTO entities (key, declared) VALUES (?1, 0)")?
        .execute([key])?;
    let id = connection.last_insert_rowid();
    insert_name(connection, id, 0, key)?;
    created.push(key.to_owned());
    Ok(id)
}

/// Observations that were checked and redacted, which needs no transaction.
pub(crate) struct CheckedObservations<'a> {
    observations: Vec<(&'a Observation, CheckedObject<'a>)>,
    redacted: usize,
}

enum CheckedObject<'a> {
    Entity(&'a str),
    Value(Cow<'a, str>),
}

impl<'a> CheckedObservations<'a> {
    pub(crate) fn new(redaction: &Redaction, observations: &'a [Observation]) -> Result<Self> {
        let mut redaction = RedactionPass::new(redaction);
        let observations = observations
            .iter()
            .map(|observation| Ok((observation, check(&mut redaction, observation)?)))
            .collect::<Result<_>>()?;
        Ok(Self {
            observations,
            redacted: redaction.changed,
        })
    }
}

fn check<'a>(
    redaction: &mut RedactionPass<'_>,
    observation: &'a Observation,
) -> Result<CheckedObject<'a>> {
    check_key("observation.subject", &observation.subject)?;
    check_key("observation.relation", &observation.relation)?;
    if !(observation.weight > 0.0 && observation.weight <= Observation::MAX_WEIGHT) {
        return Err(Error::invalid(
            "observation.weight",
            format!(
                "must be more than 0 and at most {:e}",
                Observation::MAX_WEIGHT
            ),
        ));
    }
    match &observation.object {
        Object::Entity(id) => {
            check_key("observation.object", id)?;
            Ok(CheckedObject::Entity(id))
        }
        Object::Value(text) => {
            let text = redaction.text(text)?;
            if text.trim().is_empty() {
                return Err(Error::invalid("observation.object", "must not be empty"));
            }
            check_text("observation.object", &text)?;
            Ok(CheckedObject::Value(text))
        }
    }
}

pub(crate) fn observe(
    connection: &Connection,
    checked: &CheckedObservations<'_>,
) -> Result<Observed> {
    let mut result = Observed {
        redacted: checked.redacted,
        ..Observed::default()
    };
    let now = Timestamp::now();
    let mut specs: HashMap<&str, RelationSpec> = HashMap::new();
    // States with an observation out of order are derived once at the end, so that a history loaded newest first does
    // not derive them for every line.
    let mut out_of_order: BTreeSet<Group> = BTreeSet::new();

    for (observation, object) in &checked.observations {
        let (source, n) = resolve_origin(connection, observation.source.as_ref())?;
        let subject = find_or_create(
            connection,
            &observation.subject,
            &mut result.entities_created,
        )?;
        let object = match object {
            CheckedObject::Entity(id) => ObjectKey {
                entity: Some(find_or_create(
                    connection,
                    id,
                    &mut result.entities_created,
                )?),
                value: None,
            },
            CheckedObject::Value(text) => ObjectKey {
                entity: None,
                value: Some(text.clone().into_owned()),
            },
        };
        let at = observation.at.unwrap_or(now);
        let fact = params![
            subject,
            observation.relation,
            object.entity,
            object.value,
            at.as_millis(),
            observation.weight,
            source,
            n,
        ];
        let known = connection
            .prepare_cached(
                "SELECT 1 FROM observations WHERE subject_id = ?1 AND relation = ?2 \
                 AND object_id IS ?3 AND object_value IS ?4 AND at = ?5 AND weight = ?6 \
                 AND source_id IS ?7 AND n IS ?8",
            )?
            .exists(fact)?;
        if known {
            result.unchanged += 1;
            continue;
        }
        connection
            .prepare_cached(
                "INSERT INTO observations \
                 (subject_id, relation, object_id, object_value, at, weight, source_id, n) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(fact)?;
        let id = connection.last_insert_rowid();
        result.added += 1;

        let spec = match specs.get(observation.relation.as_str()) {
            Some(spec) => spec.clone(),
            None => {
                let spec = edges::spec(connection, &observation.relation)?;
                specs.insert(&observation.relation, spec.clone());
                spec
            }
        };
        let group = (root(connection, subject)?, observation.relation.clone());
        let object = ObjectKey {
            entity: object.entity.map(|id| root(connection, id)).transpose()?,
            ..object
        };
        if out_of_order.contains(&group) {
            continue;
        }
        if !edges::apply(
            connection,
            id,
            &group,
            &spec,
            &object,
            at,
            observation.weight,
        )? {
            out_of_order.insert(group);
        }
    }
    for group in &out_of_order {
        edges::rebuild(connection, group)?;
    }
    Ok(result)
}

fn resolve_origin(
    connection: &Connection,
    origin: Option<&Origin>,
) -> Result<(Option<i64>, Option<u32>)> {
    match origin {
        None => Ok((None, None)),
        Some(Origin::Source(id)) => {
            let source = sources::find(connection, id)?.ok_or_else(|| Error::missing_source(id))?;
            Ok((Some(source.id), None))
        }
        Some(Origin::Item(reference)) => {
            let (source, n) = sources::resolve(connection, reference)?;
            Ok((Some(source), Some(n)))
        }
    }
}

pub(crate) fn declare_relation(connection: &Connection, spec: &RelationSpec) -> Result<()> {
    check_key("relation.name", &spec.name)?;
    let half_life = match (spec.kind, spec.half_life_days) {
        (RelationKind::State, None) => None,
        (RelationKind::State, Some(_)) => {
            return Err(Error::invalid(
                "relation.half_life_days",
                "a state does not fade",
            ));
        }
        (RelationKind::Event, Some(days)) if !(days > 0.0 && days.is_finite()) => {
            return Err(Error::invalid(
                "relation.half_life_days",
                "must be a positive number",
            ));
        }
        (RelationKind::Event, days) => Some(days.unwrap_or(RelationSpec::DEFAULT_HALF_LIFE_DAYS)),
    };
    let spec = RelationSpec {
        half_life_days: half_life,
        ..spec.clone()
    };
    let before = edges::spec(connection, &spec.name)?;
    connection
        .prepare_cached(
            "INSERT INTO relations (name, kind, half_life_days) VALUES (?1, ?2, ?3) \
             ON CONFLICT (name) DO UPDATE SET kind = ?2, half_life_days = ?3",
        )?
        .execute(params![
            spec.name,
            match spec.kind {
                RelationKind::State => "state",
                RelationKind::Event => "event",
            },
            half_life
        ])?;
    if before != spec {
        let subjects: Vec<i64> = connection
            .prepare_cached("SELECT DISTINCT subject_id FROM edges WHERE relation = ?1")?
            .query_map([&spec.name], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for subject in subjects {
            edges::rebuild(connection, &(subject, spec.name.clone()))?;
        }
    }
    Ok(())
}

pub(crate) fn merge(connection: &Connection, keep: &str, duplicate: &str) -> Result<()> {
    let kept = root(connection, require(connection, keep)?)?;
    let merged = require(connection, duplicate)?;
    if root(connection, merged)? != merged {
        return Err(Error::invalid(
            "merge.duplicate",
            format!("{duplicate:?} is already merged into another entity"),
        ));
    }
    if kept == merged {
        return Err(Error::invalid(
            "merge.duplicate",
            format!("{keep:?} and {duplicate:?} are the same entity"),
        ));
    }
    regroup(connection, &[kept, merged], |connection| {
        set_merged(connection, merged, Some(kept))
    })
}

/// Records a merge as it is stored, without following other merges. Used by an import, before there are edges.
pub(crate) fn restore_merge(connection: &Connection, duplicate: &str, into: &str) -> Result<()> {
    let merged = require(connection, duplicate)?;
    let target = require(connection, into)?;
    if root(connection, merged)? != merged || root(connection, target)? == merged {
        return Err(Error::invalid(
            "merge.duplicate",
            format!("{duplicate:?} cannot be merged into {into:?}"),
        ));
    }
    set_merged(connection, merged, Some(target))
}

fn set_merged(connection: &Connection, entity: i64, into: Option<i64>) -> Result<()> {
    connection
        .prepare_cached("UPDATE entities SET merged_into = ?2 WHERE id = ?1")?
        .execute(params![entity, into])?;
    Ok(())
}

pub(crate) fn unmerge(connection: &Connection, duplicate: &str) -> Result<()> {
    let merged = require(connection, duplicate)?;
    let kept = root(connection, merged)?;
    if kept == merged {
        return Err(Error::invalid(
            "merge.duplicate",
            format!("{duplicate:?} is not merged into another entity"),
        ));
    }
    regroup(connection, &[kept, merged], |connection| {
        set_merged(connection, merged, None)
    })
}

/// Changes which entities belong together and derives every edge again that touches one of them.
fn regroup(
    connection: &Connection,
    entities: &[i64],
    change: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let mut groups: BTreeSet<Group> = BTreeSet::new();
    for entity in entities {
        let mut statement = connection.prepare_cached(
            "SELECT DISTINCT subject_id, relation FROM edges WHERE subject_id = ?1 OR object_id = ?1",
        )?;
        let touching = statement.query_map([entity], |row| Ok((row.get(0)?, row.get(1)?)))?;
        for group in touching {
            groups.insert(group?);
        }
    }
    // An edge of the subject may belong to any of the entities afterwards.
    let own: BTreeSet<String> = groups
        .iter()
        .filter(|(subject, _)| entities.contains(subject))
        .map(|(_, relation)| relation.clone())
        .collect();
    for entity in entities {
        groups.extend(own.iter().map(|relation| (*entity, relation.clone())));
    }
    change(connection)?;
    for (subject, relation) in &groups {
        if root(connection, *subject)? == *subject {
            edges::rebuild(connection, &(*subject, relation.clone()))?;
        } else {
            connection
                .prepare_cached("DELETE FROM edges WHERE subject_id = ?1 AND relation = ?2")?
                .execute(params![subject, relation])?;
        }
    }
    Ok(())
}

/// What went with a source.
pub(crate) struct RemovedFacts {
    pub(crate) observations: usize,
    pub(crate) entities: usize,
}

/// Removes the observations made from a source, or from one item of it, and the entities that only existed because of
/// them.
pub(crate) fn remove_observations(
    connection: &Connection,
    source_id: i64,
    n: Option<u32>,
) -> Result<RemovedFacts> {
    let removed = collect(
        connection,
        "SELECT id, subject_id, object_id, edge_id FROM observations \
         WHERE source_id = ?1 AND (?2 IS NULL OR n = ?2)",
        params![source_id, n],
    )?;
    remove(connection, &removed)
}

/// Removes the observation that is stored exactly like this one. `value` is its literal object, the way the redaction leaves
/// it.
pub(crate) fn delete_observation(
    connection: &Connection,
    observation: &Observation,
    value: Option<&str>,
) -> Result<RemovedFacts> {
    let missing = || {
        Error::NotFound(Missing::Observation {
            subject: observation.subject.clone(),
            relation: observation.relation.clone(),
        })
    };
    let at = observation.at.ok_or_else(|| {
        let reason = "is needed to tell observations of the same fact apart";
        Error::invalid("observation.at", reason)
    })?;
    let entity = |key: &str| find(connection, key)?.ok_or_else(missing);
    let subject = entity(&observation.subject)?;
    let object = match &observation.object {
        Object::Entity(key) => Some(entity(key)?),
        Object::Value(_) => None,
    };
    let (source, n) = resolve_origin(connection, observation.source.as_ref())?;
    let removed = collect(
        connection,
        "SELECT id, subject_id, object_id, edge_id FROM observations \
         WHERE subject_id = ?1 AND relation = ?2 AND object_id IS ?3 AND object_value IS ?4 \
         AND at = ?5 AND weight = ?6 AND source_id IS ?7 AND n IS ?8",
        params![
            subject,
            observation.relation,
            object,
            value,
            at.as_millis(),
            observation.weight,
            source,
            n,
        ],
    )?;
    if removed.is_empty() {
        return Err(missing());
    }
    remove(connection, &removed)
}

/// Removes an entity, everything merged into it and every observation about them.
pub(crate) fn delete_entity(connection: &Connection, key: &str) -> Result<Deleted> {
    let entity = root(connection, require(connection, key)?)?;
    let members = members(connection, entity)?;
    let mut removed = Vec::new();
    for member in &members {
        removed.extend(collect(
            connection,
            "SELECT id, subject_id, object_id, edge_id FROM observations \
             WHERE subject_id = ?1 OR object_id = ?1",
            params![member],
        )?);
    }
    removed.sort_by_key(|observation| observation.id);
    removed.dedup_by_key(|observation| observation.id);
    // Marked as undeclared and separate, the members go like any entity without observations.
    for member in &members {
        connection
            .prepare_cached("UPDATE entities SET declared = 0, merged_into = NULL WHERE id = ?1")?
            .execute([member])?;
    }
    let facts = remove(connection, &removed)?;
    let rest = drop_orphans(connection, members)?;
    Ok(Deleted {
        observations: facts.observations,
        entities: facts.entities + rest,
        ..Deleted::default()
    })
}

struct RemovedObservation {
    id: i64,
    subject: i64,
    object: Option<i64>,
    edge: Option<i64>,
}

fn collect(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<RemovedObservation>> {
    let mut statement = connection.prepare_cached(sql)?;
    let rows = statement.query_map(params, |row| {
        Ok(RemovedObservation {
            id: row.get(0)?,
            subject: row.get(1)?,
            object: row.get(2)?,
            edge: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn remove(connection: &Connection, observations: &[RemovedObservation]) -> Result<RemovedFacts> {
    let mut edges = BTreeSet::new();
    let mut entities = BTreeSet::new();
    for observation in observations {
        connection
            .prepare_cached("DELETE FROM observations WHERE id = ?1")?
            .execute([observation.id])?;
        edges.extend(observation.edge);
        entities.insert(observation.subject);
        entities.extend(observation.object);
    }
    edges::repair(connection, &edges.into_iter().collect::<Vec<_>>())?;
    Ok(RemovedFacts {
        observations: observations.len(),
        entities: drop_orphans(connection, entities)?,
    })
}

/// Deletes those of the entities that were never declared and that no observation and no merged entity needs any more.
fn drop_orphans(connection: &Connection, entities: impl IntoIterator<Item = i64>) -> Result<usize> {
    let mut statement = connection.prepare_cached(
        "DELETE FROM entities WHERE id = ?1 AND declared = 0 \
         AND NOT EXISTS (SELECT 1 FROM observations WHERE subject_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM observations WHERE object_id = ?1) \
         AND NOT EXISTS (SELECT 1 FROM entities WHERE merged_into = ?1) \
         RETURNING merged_into",
    )?;
    let mut queue: Vec<i64> = entities.into_iter().collect();
    let mut dropped = 0;
    while let Some(entity) = queue.pop() {
        let merged_into: Option<Option<i64>> =
            statement.query_row([entity], |row| row.get(0)).optional()?;
        if let Some(merged_into) = merged_into {
            dropped += 1;
            // The entity it was merged into may have been kept only for its sake.
            queue.extend(merged_into);
        }
    }
    Ok(dropped)
}
