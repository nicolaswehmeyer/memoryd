//! The most recently updated sources, whatever they are about.

use std::cmp::Reverse;

use rusqlite::{Connection, OptionalExtension};

use super::{Channel, Found, Item, Query, Reading};
use crate::{Result, SourceKind, sources};

/// Those that are not among the hits yet, the newest first, and before them the ones of the collections the query
/// prefers. `shown` has the store and the id of each source among the hits.
pub(super) fn recent(
    readings: &mut [Reading<'_>],
    query: &Query,
    mut shown: Vec<(usize, String)>,
) -> Result<Vec<Found>> {
    let mut recent: Vec<Found> = Vec::new();
    let everywhere: &[String] = &[];
    // Without a preference the first round is the only one that finds something.
    for collections in [&query.recent_collections, everywhere] {
        let wanted = query.recent - recent.len();
        if wanted == 0 {
            break;
        }
        let mut found = Vec::new();
        for reading in &mut *readings {
            of_store(reading, query, collections, wanted, &shown, &mut found)?;
        }
        // Stable, so those of the same time stay in the order of their stores.
        found.sort_by_key(|found: &Found| Reverse(found.item.time()));
        found.truncate(wanted);
        for found in found {
            shown.extend(
                found
                    .source()
                    .map(|source| (found.store, source.to_owned())),
            );
            recent.push(found);
        }
    }
    Ok(recent)
}

fn of_store(
    reading: &mut Reading<'_>,
    query: &Query,
    collections: &[String],
    wanted: usize,
    shown: &[(usize, String)],
    found: &mut Vec<Found>,
) -> Result<()> {
    let is_shown = |id: &str| {
        let mut shown = shown.iter();
        shown.any(|(store, source)| *store == reading.index && source == id)
    };
    let connection = reading.connection;
    let most = wanted.saturating_add(shown.len());
    let sources = sources::list(connection, &query.filter, collections, most)?;
    let sources = sources.into_iter().filter(|source| !is_shown(&source.id));
    for source in sources.take(wanted) {
        let id = connection
            .prepare_cached("SELECT id FROM sources WHERE name = ?1")?
            .query_row([source.id.as_str()], |row| row.get(0))?;
        let Some(passage) = representative(connection, id, source.kind)? else {
            continue;
        };
        if let Some(candidate) = reading.candidates.get(passage)? {
            let mut last = Found::new(reading.index, Item::Passage(candidate));
            last.channels.push(Channel::Recency);
            found.push(last);
        }
    }
    Ok(())
}

/// The passage that stands for a source: the start of a document, the last turn of a conversation.
pub(super) fn representative(
    connection: &Connection,
    source: i64,
    kind: SourceKind,
) -> Result<Option<i64>> {
    let passage = connection
        .prepare_cached(match kind {
            SourceKind::Document => {
                "SELECT id FROM passages WHERE source_id = ?1 ORDER BY position LIMIT 1"
            }
            SourceKind::Conversation => {
                "SELECT id FROM passages WHERE source_id = ?1 ORDER BY n DESC, part LIMIT 1"
            }
        })?
        .query_row([source], |row| row.get(0))
        .optional()?;
    Ok(passage)
}
