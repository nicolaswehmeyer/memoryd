//! The graph channel: entities named in the query, their facts that have to do with the query, and the passages these
//! facts were found in.
//!
//! A name in a question says who it is about, not what is asked. "What did Mira say about the budget?" is no request
//! for everything that is known about Mira. So a fact counts only when the query names more of it than one entity: the
//! entity at its other end, or a word of the relation or the object. Only when the query has nothing but names, as in
//! "Who is Mira?", every fact counts.

use rusqlite::{Connection, params};

use super::lexical::Matches;
use crate::graph::{self, EntityInfo, Object};
use crate::text::{content_words, index_words};
use crate::{Filter, Language, Result, Timestamp};

/// Facts of one entity that are looked at, the strongest first. An entity everything is connected to has thousands.
const MAX_FACTS: usize = 512;

/// An entity as a hit: the facts that have to do with the query, one per line.
pub(super) struct EntityCard {
    pub(super) entity: EntityInfo,
    pub(super) text: String,
    pub(super) time: Timestamp,
    /// Whether the query asks for the entity itself and not for something about it.
    pub(super) is_subject: bool,
}

#[derive(Default)]
pub(super) struct GraphResults {
    /// In the order the query names them.
    pub(super) entities: Vec<EntityCard>,
    /// Passages, those of the facts first that have most to do with the query. Not filtered by kind.
    pub(super) passages: Vec<i64>,
}

pub(super) fn find(
    connection: &Connection,
    text: &str,
    languages: &[Language],
    now: Timestamp,
    filter: &Filter,
    max_facts: usize,
    matches: &Matches,
) -> Result<GraphResults> {
    let links = graph::links(connection, text, languages)?;
    let names: Vec<_> = links.iter().map(|link| link.start..link.end).collect();
    let content = content_words(text, languages, &names);
    let is_subject = content.is_empty();
    let mut entities: Vec<i64> = Vec::new();
    for link in &links {
        if !entities.contains(&link.entity) {
            entities.push(link.entity);
        }
    }

    let mut results = GraphResults::default();
    let mut passages: Vec<(usize, i64)> = Vec::new();
    for &entity in &entities {
        let mut facts = Vec::new();
        for fact in graph::strongest(connection, entity, None, now)?
            .into_iter()
            .take(MAX_FACTS)
        {
            let other = fact.other_end(entity);
            let is_linked = other.is_some_and(|other| entities.contains(&other));
            let words = format!("{} {}", fact.relation, fact.other_name(connection, entity)?);
            let words = index_words(&words, languages);
            let named = content
                .iter()
                .filter(|stems| words.split(' ').any(|word| stems.iter().any(|s| s == word)))
                .count();
            let support = named + usize::from(is_linked);
            if support > 0 || is_subject {
                facts.push((support, fact));
            }
        }
        // Stable, so facts with equal support stay in the order of their strength.
        facts.sort_by_key(|(support, _)| std::cmp::Reverse(*support));

        let mut lines = Vec::new();
        let mut latest: Option<Timestamp> = None;
        for (support, fact) in facts {
            if lines.len() == max_facts {
                break;
            }
            let Some(found) = graph::evidence(connection, fact.id, now, filter)? else {
                // Without a filter the fact has an observation, so this only drops what the filter excludes.
                continue;
            };
            if let Some((source, n)) = found.item
                && let Some(passage) = best_part(connection, source, n, matches)?
            {
                passages.push((support, passage));
            }
            let edge = fact.resolve(connection)?;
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
                entity: graph::entity_info(connection, entity)?,
                text: lines.join("\n"),
                time,
                is_subject,
            });
        }
    }
    passages.sort_by_key(|(support, _)| std::cmp::Reverse(*support));
    for (_, passage) in passages {
        if !results.passages.contains(&passage) {
            results.passages.push(passage);
        }
    }
    Ok(results)
}

/// The piece of a turn or passage that matches the query best, the first one if none does.
fn best_part(
    connection: &Connection,
    source: i64,
    n: u32,
    matches: &Matches,
) -> Result<Option<i64>> {
    let parts: Vec<i64> = connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1 AND n = ?2 ORDER BY part")?
        .query_map(params![source, n], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(parts.into_iter().reduce(|best, id| {
        if matches.score(id) > matches.score(best) {
            id
        } else {
            best
        }
    }))
}
