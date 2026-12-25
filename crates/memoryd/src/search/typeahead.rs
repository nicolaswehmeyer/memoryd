//! Search while somebody types: every word of the query is the start of one, and an item has to have them all.
//!
//! No score of relevance decides, so that the order stays calm from one letter to the next: titles come first, then what
//! has more of the words in full, and what is newer among those. Only the newest matches are looked at, which bounds the
//! time in any store.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::recent::representative;
use super::{Channel, Found, Item, Query, Reading};
use crate::db::typeahead;
use crate::text::spelled_words;
use crate::{Error, ItemKind, Result, SourceKind};

/// Matches that go into the order.
const DEPTH: usize = 200;
/// Matches read at most when a filter keeps most of them out.
const MOST_READ: usize = 50_000;

pub(super) fn find(reading: &mut Reading<'_>, query: &Query) -> Result<Vec<Found>> {
    if !typeahead::is_on(reading.connection)? {
        return Err(Error::invalid(
            "query.mode",
            "this store has no index for typeahead, build it with set_typeahead",
        ));
    }
    let words = spelled_words(&query.text);
    let mut found = Vec::new();
    if words.is_empty()
        || !query.filter.allows_kind(ItemKind::Document)
            && !query.filter.allows_kind(ItemKind::Turn)
    {
        return Ok(found);
    }
    let depth = DEPTH.max(query.depth());
    let starts: Vec<String> = words.iter().map(|word| format!("\"{word}\" *")).collect();
    let all = starts.join(" AND ");

    // Titles, under the ids below zero.
    for source in newest(reading, &all, true, depth)? {
        if let Some(passage) = shown_for(reading, -source)? {
            add(reading, &mut found, passage, 2.0)?;
        }
    }
    let passages = newest(reading, &all, false, depth)?;
    let mut in_full: HashMap<i64, usize> = HashMap::new();
    for word in &words {
        for passage in newest(reading, &format!("\"{word}\" AND {all}"), false, depth)? {
            *in_full.entry(passage).or_default() += 1;
        }
    }
    let mut passages: Vec<(usize, i64)> = passages
        .into_iter()
        .filter(|passage| !in_full.contains_key(passage))
        .map(|passage| (0, passage))
        .chain(in_full.iter().map(|(passage, count)| (*count, *passage)))
        .collect();
    passages.sort_by_key(|entry| Reverse(*entry));
    for (count, passage) in passages.into_iter().take(depth) {
        add(
            reading,
            &mut found,
            passage,
            count as f64 / words.len() as f64,
        )?;
    }
    found.sort_by_key(|found| Reverse(found.item.time()));
    Ok(found)
}

fn add(reading: &mut Reading<'_>, found: &mut Vec<Found>, passage: i64, score: f64) -> Result<()> {
    let is_same =
        |found: &Found| matches!(&found.item, Item::Passage(known) if known.id == passage);
    if found.iter().any(is_same) {
        return Ok(());
    }
    if let Some(candidate) = reading.candidates.get(passage)? {
        let mut item = Found::new(reading.index, Item::Passage(candidate));
        item.channels.push(Channel::Lexical);
        item.scores.fused = score;
        found.push(item);
    }
    Ok(())
}

/// Ids of the entries that match, those stored last first, as far as the filter lets them through.
fn newest(
    reading: &mut Reading<'_>,
    expression: &str,
    titles: bool,
    limit: usize,
) -> Result<Vec<i64>> {
    let scope = reading.candidates.scope();
    let mut statement = reading.connection.prepare_cached(if titles {
        "SELECT rowid FROM typeahead_fts WHERE typeahead_fts MATCH ?1 AND rowid < 0 ORDER BY rowid"
    } else {
        "SELECT rowid FROM typeahead_fts WHERE typeahead_fts MATCH ?1 AND rowid > 0 ORDER BY rowid DESC"
    })?;
    let mut source_of = reading
        .connection
        .prepare_cached("SELECT source_id FROM passages WHERE id = ?1")?;
    let mut rows = statement.query([expression])?;
    let (mut found, mut read) = (Vec::new(), 0);
    while found.len() < limit
        && read < MOST_READ
        && let Some(row) = rows.next()?
    {
        read += 1;
        let id: i64 = row.get(0)?;
        // What a title leads to is looked at later.
        if titles || scope.is_everything() || {
            let source = source_of.query_row([id], |row| row.get(0))?;
            scope.allows(source, id)
        } {
            found.push(id);
        }
    }
    Ok(found)
}

fn shown_for(reading: &Reading<'_>, source: i64) -> Result<Option<i64>> {
    let kind: String = reading
        .connection
        .prepare_cached("SELECT kind FROM sources WHERE id = ?1")?
        .query_row([source], |row| row.get(0))?;
    representative(reading.connection, source, SourceKind::parse(&kind)?)
}
