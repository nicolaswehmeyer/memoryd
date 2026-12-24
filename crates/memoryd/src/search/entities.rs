//! The graph channel: entities named in the query and the passages their facts were found in.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::graph::{self, EntityInfo, Object};
use crate::{Filter, Language, Result, Timestamp};

/// An entity as a hit: its strongest facts, one per line.
pub(super) struct EntityCard {
    pub(super) entity: EntityInfo,
    pub(super) text: String,
    pub(super) time: Timestamp,
}

#[derive(Default)]
pub(super) struct GraphResults {
    /// In the order the query names them.
    pub(super) entities: Vec<EntityCard>,
    /// Passages, those of the strongest facts first. Not filtered by kind.
    pub(super) passages: Vec<i64>,
}

pub(super) fn find(
    connection: &Connection,
    text: &str,
    languages: &[Language],
    now: Timestamp,
    filter: &Filter,
    max_edges: usize,
    evidence: &HashMap<i64, f64>,
) -> Result<GraphResults> {
    let mut results = GraphResults::default();
    let mut seen: Vec<i64> = Vec::new();
    for link in graph::links(connection, text, languages)? {
        if seen.contains(&link.entity) {
            continue;
        }
        seen.push(link.entity);
        let mut lines = Vec::new();
        let mut latest: Option<Timestamp> = None;
        for edge in graph::strongest(connection, link.entity, None, now)? {
            if lines.len() == max_edges {
                break;
            }
            let Some(found) = graph::evidence(connection, edge.id, now, filter)? else {
                // Without a filter the edge has an observation, so this only drops what the filter excludes.
                continue;
            };
            if let Some((source, n)) = found.item
                && let Some(passage) = best_part(connection, source, n, evidence)?
                && !results.passages.contains(&passage)
            {
                results.passages.push(passage);
            }
            let edge = edge.resolve(connection)?;
            latest = latest.max(Some(edge.last_seen));
            let object = match (&edge.object, &edge.object_name) {
                (_, Some(name)) | (Object::Value(name) | Object::Entity(name), None) => name,
            };
            // The day is enough here; `neighbors` has the exact times.
            let day = edge.last_seen.to_string();
            let day = day.split('T').next().unwrap_or_default();
            lines.push(format!(
                "{} {} {object} ({day})",
                edge.subject_name, edge.relation
            ));
        }
        if let Some(time) = latest {
            results.entities.push(EntityCard {
                entity: graph::entity_info(connection, link.entity)?,
                text: lines.join("\n"),
                time,
            });
        }
    }
    Ok(results)
}

/// The piece of a turn or passage that matches the query best, the first one if none does.
fn best_part(
    connection: &Connection,
    source: i64,
    n: u32,
    evidence: &HashMap<i64, f64>,
) -> Result<Option<i64>> {
    let parts: Vec<i64> = connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1 AND n = ?2 ORDER BY part")?
        .query_map(params![source, n], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let score = |id: &i64| evidence.get(id).copied().unwrap_or(0.0);
    Ok(parts
        .into_iter()
        .reduce(|best, id| if score(&id) > score(&best) { id } else { best }))
}
