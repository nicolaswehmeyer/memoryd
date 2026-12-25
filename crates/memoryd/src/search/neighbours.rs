//! The turns beside a hit: the question it answers, or the answer to it.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use rusqlite::{Connection, params};

use super::{Channel, Found, Item, Reading};
use crate::{Result, SourceKind};

/// The best hits whose neighbours are looked at.
const HITS: usize = 100;
/// A turn of this many characters gets half of the share, and a longer one less. A short one cannot be understood alone, as
/// in "What did they say?" and "Not much."
const SHORT_CHARS: f64 = 200.0;

/// The store, the source and the number of a turn.
type TurnKey = (usize, i64, u32);

/// A turn beside a hit.
struct Beside {
    /// Its first piece.
    passage: i64,
    chars: f64,
}

/// Gives the turns before and after each of the best hits `share` of its score, once and from the better one. With `new`
/// a turn that no channel found becomes a hit as well.
pub(super) fn add(
    readings: &mut [Reading<'_>],
    found: &mut Vec<Found>,
    share: f64,
    new: bool,
) -> Result<()> {
    if share <= 0.0 {
        return Ok(());
    }
    let Some(first) = readings.first().map(|reading| reading.index) else {
        return Ok(());
    };
    // The best piece of each turn that was found.
    let mut known: HashMap<TurnKey, usize> = HashMap::new();
    for (index, item) in found.iter().enumerate() {
        if let Some(turn) = turn_of(item) {
            let best = known.entry(turn).or_insert(index);
            if item.scores.fused > found[*best].scores.fused {
                *best = index;
            }
        }
    }
    let mut hits: Vec<(TurnKey, usize)> = known.iter().map(|(turn, at)| (*turn, *at)).collect();
    hits.sort_by(|(a_turn, a), (b_turn, b)| {
        let score = |index: &usize| found[*index].scores.fused;
        score(b).total_cmp(&score(a)).then(a_turn.cmp(b_turn))
    });

    let mut gains: HashMap<TurnKey, (f64, i64)> = HashMap::new();
    for ((store, source, n), index) in hits.into_iter().take(HITS) {
        let score = found[index].scores.fused;
        let connection = readings[store - first].connection;
        for (n, beside) in turns_beside(connection, source, n)? {
            let gain = share * score * SHORT_CHARS / (SHORT_CHARS + beside.chars);
            match gains.entry((store, source, n)) {
                Entry::Occupied(mut best) if best.get().0 < gain => {
                    best.insert((gain, beside.passage));
                }
                Entry::Occupied(_) => {}
                Entry::Vacant(place) => {
                    place.insert((gain, beside.passage));
                }
            }
        }
    }
    let mut gains: Vec<_> = gains.into_iter().collect();
    // The order of a map is not the same in every run.
    gains.sort_by_key(|(turn, _)| *turn);
    for (turn, (gain, passage)) in gains {
        if let Some(index) = known.get(&turn) {
            found[*index].scores.fused += gain;
        } else if new && let Some(candidate) = readings[turn.0 - first].candidates.get(passage)? {
            let mut item = Found::new(turn.0, Item::Passage(candidate));
            item.channels.push(Channel::Neighbours);
            item.scores.fused = gain;
            found.push(item);
        }
    }
    Ok(())
}

fn turn_of(found: &Found) -> Option<TurnKey> {
    match &found.item {
        Item::Passage(candidate) if candidate.kind == SourceKind::Conversation => {
            Some((found.store, candidate.source_id, candidate.n))
        }
        _ => None,
    }
}

fn turns_beside(connection: &Connection, source: i64, n: u32) -> Result<Vec<(u32, Beside)>> {
    let mut statement = connection.prepare_cached(
        "SELECT n, id, sum(length(text)), min(part) FROM passages \
         WHERE source_id = ?1 AND n IN (?2, ?3) GROUP BY n",
    )?;
    let n = i64::from(n);
    let beside = statement.query_map(params![source, n - 1, n + 1], |row| {
        let beside = Beside {
            passage: row.get(1)?,
            chars: row.get(2)?,
        };
        Ok((row.get(0)?, beside))
    })?;
    Ok(beside.collect::<rusqlite::Result<_>>()?)
}
