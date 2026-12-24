//! Derives edges from observations.
//!
//! An event edge gathers every observation of one object. A state edge gathers a run of consecutive observations of the
//! same object, so a state that comes back after another one gets a second edge.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::types::{RelationKind, RelationSpec};
use crate::sources::timestamp;
use crate::{Error, Result, Timestamp};

const MILLIS_PER_DAY: f64 = 86_400_000.0;

/// The subject and relation whose state edges depend on each other.
pub(super) type Group = (i64, String);

/// An object as the tables store it: an entity or a literal, never both.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ObjectKey {
    pub(super) entity: Option<i64>,
    pub(super) value: Option<String>,
}

/// What the edge remembers of its observations.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Summary {
    pub(super) count: i64,
    /// As of `last_seen`.
    pub(super) weight: f64,
    pub(super) valid_from: Timestamp,
    pub(super) last_seen: Timestamp,
}

impl Summary {
    fn new(at: Timestamp, weight: f64) -> Self {
        Self {
            count: 1,
            weight,
            valid_from: at,
            last_seen: at,
        }
    }

    /// Adds an observation. The order does not matter beyond rounding.
    fn absorb(&mut self, at: Timestamp, weight: f64, half_life_days: Option<f64>) {
        if at >= self.last_seen {
            self.weight = fade(self.weight, self.last_seen, at, half_life_days) + weight;
            self.last_seen = at;
        } else {
            self.weight += fade(weight, at, self.last_seen, half_life_days);
        }
        self.valid_from = self.valid_from.min(at);
        self.count += 1;
    }

    pub(super) fn of(
        observations: impl IntoIterator<Item = (Timestamp, f64)>,
        half_life_days: Option<f64>,
    ) -> Option<Self> {
        let mut observations = observations.into_iter();
        let (at, weight) = observations.next()?;
        let mut summary = Self::new(at, weight);
        for (at, weight) in observations {
            summary.absorb(at, weight, half_life_days);
        }
        Some(summary)
    }
}

/// The weight after the time between `from` and `to`; unchanged without a half-life.
pub(super) fn fade(
    weight: f64,
    from: Timestamp,
    to: Timestamp,
    half_life_days: Option<f64>,
) -> f64 {
    let Some(half_life) = half_life_days else {
        return weight;
    };
    let days = (to.as_millis() - from.as_millis()) as f64 / MILLIS_PER_DAY;
    weight * (-days / half_life).exp2()
}

/// The declared meaning of a relation, or the default: an event with a half-life of a year.
pub(super) fn spec(connection: &Connection, relation: &str) -> Result<RelationSpec> {
    let declared = connection
        .prepare_cached("SELECT kind, half_life_days, name FROM relations WHERE name = ?1")?
        .query_row([relation], read_spec)
        .optional()?;
    Ok(declared
        .unwrap_or_else(|| RelationSpec::event(relation, RelationSpec::DEFAULT_HALF_LIFE_DAYS)))
}

pub(crate) fn declared_specs(connection: &Connection) -> Result<Vec<RelationSpec>> {
    let specs = connection
        .prepare_cached("SELECT kind, half_life_days, name FROM relations ORDER BY name")?
        .query_map([], read_spec)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(specs)
}

fn read_spec(row: &Row<'_>) -> rusqlite::Result<RelationSpec> {
    // The schema allows only the two kinds.
    let kind = if row.get_ref(0)?.as_str()? == "state" {
        RelationKind::State
    } else {
        RelationKind::Event
    };
    Ok(RelationSpec {
        name: row.get(2)?,
        kind,
        half_life_days: row.get(1)?,
    })
}

/// Adds one new observation to the edges without looking at the others. Returns false when it lies in the past of a
/// state, in which case the caller has to [`rebuild`] the group.
pub(super) fn apply(
    connection: &Connection,
    observation_id: i64,
    group: &Group,
    spec: &RelationSpec,
    object: &ObjectKey,
    at: Timestamp,
    weight: f64,
) -> Result<bool> {
    let (subject, relation) = group;
    let edge = match spec.kind {
        RelationKind::Event => {
            let found = connection
                .prepare_cached(
                    "SELECT id, count, weight, valid_from, last_seen FROM edges \
                     WHERE subject_id = ?1 AND relation = ?2 AND object_id IS ?3 AND object_value IS ?4",
                )?
                .query_row(
                    params![subject, relation, object.entity, object.value],
                    |row| Ok((row.get(0)?, read_summary(row, 1)?)),
                )
                .optional()?;
            match found {
                Some((edge, summary)) => {
                    extend(connection, edge, summary, at, weight, spec.half_life_days)?;
                    edge
                }
                None => insert(connection, group, object, &Summary::new(at, weight), None)?,
            }
        }
        RelationKind::State => {
            let open = connection
                .prepare_cached(
                    "SELECT id, count, weight, valid_from, last_seen, object_id, object_value FROM edges \
                     WHERE subject_id = ?1 AND relation = ?2 AND valid_to IS NULL",
                )?
                .query_row(params![subject, relation], |row| {
                    let current = ObjectKey {
                        entity: row.get(5)?,
                        value: row.get(6)?,
                    };
                    Ok((row.get::<_, i64>(0)?, read_summary(row, 1)?, current))
                })
                .optional()?;
            match open {
                Some((_, summary, _)) if at < summary.last_seen => return Ok(false),
                Some((edge, summary, current)) if current == *object => {
                    extend(connection, edge, summary, at, weight, spec.half_life_days)?;
                    edge
                }
                open => {
                    if let Some((previous, ..)) = open {
                        connection
                            .prepare_cached("UPDATE edges SET valid_to = ?2 WHERE id = ?1")?
                            .execute(params![previous, at.as_millis()])?;
                    }
                    insert(connection, group, object, &Summary::new(at, weight), None)?
                }
            }
        }
    };
    set_edge(connection, observation_id, edge)?;
    Ok(true)
}

/// Derives all edges of a subject and a relation again.
pub(super) fn rebuild(connection: &Connection, group: &Group) -> Result<()> {
    struct Draft {
        object: ObjectKey,
        observations: Vec<(i64, Timestamp, f64)>,
    }

    let (subject, relation) = group;
    connection
        .prepare_cached("DELETE FROM edges WHERE subject_id = ?1 AND relation = ?2")?
        .execute(params![subject, relation])?;
    let spec = spec(connection, relation)?;

    let mut drafts: Vec<Draft> = Vec::new();
    let mut by_object: HashMap<ObjectKey, usize> = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT id, object_id, object_value, at, weight FROM observations \
         WHERE subject_id = ?1 AND relation = ?2",
    )?;
    let mut observations = Vec::new();
    for member in members(connection, *subject)? {
        let mut rows = statement.query(params![member, relation])?;
        while let Some(row) = rows.next()? {
            let object = ObjectKey {
                entity: row
                    .get::<_, Option<i64>>(1)?
                    .map(|entity| root(connection, entity))
                    .transpose()?,
                value: row.get(2)?,
            };
            let id: i64 = row.get(0)?;
            observations.push((timestamp(row, 3)?, id, object, row.get::<_, f64>(4)?));
        }
    }
    observations.sort_by_key(|(at, id, ..)| (*at, *id));
    for (at, id, object, weight) in observations {
        let draft = match spec.kind {
            RelationKind::Event => by_object.get(&object).copied(),
            RelationKind::State => drafts
                .last()
                .is_some_and(|draft| draft.object == object)
                .then(|| drafts.len() - 1),
        };
        match draft {
            Some(index) => drafts[index].observations.push((id, at, weight)),
            None => {
                if spec.kind == RelationKind::Event {
                    by_object.insert(object.clone(), drafts.len());
                }
                drafts.push(Draft {
                    object,
                    observations: vec![(id, at, weight)],
                });
            }
        }
    }

    for (index, draft) in drafts.iter().enumerate() {
        let facts = draft
            .observations
            .iter()
            .map(|(_, at, weight)| (*at, *weight));
        let Some(summary) = Summary::of(facts, spec.half_life_days) else {
            continue;
        };
        let closed_by = match spec.kind {
            RelationKind::Event => None,
            RelationKind::State => drafts
                .get(index + 1)
                .and_then(|next| next.observations.first())
                .map(|(_, at, _)| *at),
        };
        let edge = insert(connection, group, &draft.object, &summary, closed_by)?;
        for (observation, ..) in &draft.observations {
            set_edge(connection, *observation, edge)?;
        }
    }
    Ok(())
}

/// Brings the edges up to date after observations were removed. Event edges are independent of each other, so only the
/// ones that lost an observation are derived again.
pub(super) fn repair(connection: &Connection, edges: &[i64]) -> Result<()> {
    let mut groups: BTreeSet<Group> = BTreeSet::new();
    for edge in edges {
        let group: Group = connection
            .prepare_cached("SELECT subject_id, relation FROM edges WHERE id = ?1")?
            .query_row([edge], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let spec = spec(connection, &group.1)?;
        if spec.kind == RelationKind::State {
            groups.insert(group);
            continue;
        }
        let observations: Vec<(Timestamp, f64)> = connection
            .prepare_cached(
                "SELECT at, weight FROM observations WHERE edge_id = ?1 ORDER BY at, id",
            )?
            .query_map([edge], |row| Ok((timestamp(row, 0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        match Summary::of(observations, spec.half_life_days) {
            Some(summary) => update(connection, *edge, &summary)?,
            None => {
                connection
                    .prepare_cached("DELETE FROM edges WHERE id = ?1")?
                    .execute([edge])?;
            }
        }
    }
    for group in &groups {
        rebuild(connection, group)?;
    }
    Ok(())
}

fn read_summary(row: &Row<'_>, first: usize) -> rusqlite::Result<Summary> {
    Ok(Summary {
        count: row.get(first)?,
        weight: row.get(first + 1)?,
        valid_from: timestamp(row, first + 2)?,
        last_seen: timestamp(row, first + 3)?,
    })
}

fn extend(
    connection: &Connection,
    edge: i64,
    mut summary: Summary,
    at: Timestamp,
    weight: f64,
    half_life_days: Option<f64>,
) -> Result<()> {
    summary.absorb(at, weight, half_life_days);
    update(connection, edge, &summary)
}

fn update(connection: &Connection, edge: i64, summary: &Summary) -> Result<()> {
    connection
        .prepare_cached(
            "UPDATE edges SET count = ?2, weight = ?3, valid_from = ?4, last_seen = ?5 WHERE id = ?1",
        )?
        .execute(params![
            edge,
            summary.count,
            summary.weight,
            summary.valid_from.as_millis(),
            summary.last_seen.as_millis(),
        ])?;
    Ok(())
}

fn insert(
    connection: &Connection,
    (subject, relation): &Group,
    object: &ObjectKey,
    summary: &Summary,
    valid_to: Option<Timestamp>,
) -> Result<i64> {
    connection
        .prepare_cached(
            "INSERT INTO edges (subject_id, relation, object_id, object_value, count, weight, \
                                valid_from, last_seen, valid_to) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?
        .execute(params![
            subject,
            relation,
            object.entity,
            object.value,
            summary.count,
            summary.weight,
            summary.valid_from.as_millis(),
            summary.last_seen.as_millis(),
            valid_to.map(Timestamp::as_millis),
        ])?;
    Ok(connection.last_insert_rowid())
}

fn set_edge(connection: &Connection, observation: i64, edge: i64) -> Result<()> {
    connection
        .prepare_cached("UPDATE observations SET edge_id = ?2 WHERE id = ?1")?
        .execute([observation, edge])?;
    Ok(())
}

/// The entity that is left after following all merges.
pub(super) fn root(connection: &Connection, entity: i64) -> Result<i64> {
    let mut statement =
        connection.prepare_cached("SELECT merged_into FROM entities WHERE id = ?1")?;
    let mut current = entity;
    let mut seen = HashSet::new();
    while let Some(next) = statement.query_row([current], |row| row.get::<_, Option<i64>>(0))? {
        if !seen.insert(current) {
            return Err(merge_cycle());
        }
        current = next;
    }
    Ok(current)
}

/// An entity and everything merged into it, directly or through others; the entity itself comes first.
pub(super) fn members(connection: &Connection, entity: i64) -> Result<Vec<i64>> {
    let mut statement =
        connection.prepare_cached("SELECT id FROM entities WHERE merged_into = ?1 ORDER BY id")?;
    let mut members = vec![entity];
    let mut seen = HashSet::from([entity]);
    let mut next = 0;
    while let Some(entity) = members.get(next).copied() {
        for direct in statement.query_map([entity], |row| row.get(0))? {
            let direct = direct?;
            if !seen.insert(direct) {
                return Err(merge_cycle());
            }
            members.push(direct);
        }
        next += 1;
    }
    Ok(members)
}

/// `merge` never creates one, but the file may come from somewhere else.
fn merge_cycle() -> Error {
    Error::corrupt("entities are merged in a circle")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(n: i64) -> Timestamp {
        Timestamp::from_millis(n * 86_400_000).unwrap()
    }

    #[test]
    fn weights_halve_with_the_half_life() {
        assert_eq!(fade(4.0, day(0), day(20), Some(10.0)), 1.0);
        assert_eq!(fade(4.0, day(0), day(20), None), 4.0);
    }

    #[test]
    fn the_order_of_observations_does_not_matter() {
        let facts = [(day(1), 1.0), (day(9), 2.0), (day(30), 0.5), (day(30), 1.5)];
        let forward = Summary::of(facts, Some(7.0)).unwrap();
        let backward = Summary::of(facts.into_iter().rev(), Some(7.0)).unwrap();
        assert!((forward.weight - backward.weight).abs() < 1e-12);
        assert_eq!(
            (forward.valid_from, forward.last_seen, forward.count),
            (day(1), day(30), 4)
        );
        assert_eq!(
            (backward.valid_from, backward.last_seen, backward.count),
            (day(1), day(30), 4)
        );
    }
}
