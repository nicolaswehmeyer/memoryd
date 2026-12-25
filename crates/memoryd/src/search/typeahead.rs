//! Search while somebody types: every word of the query is the start of one, and an item has to have them all.
//!
//! No score of relevance decides, so that the order stays calm from one letter to the next: a title that is just what was
//! typed comes first, then titles with the words in full, titles with their starts, and passages in the same way, and what
//! is newer among those. Only the newest matches of each kind are looked at, which bounds the time in any store.

use std::cmp::Reverse;
use std::collections::HashMap;

use super::recent::representative;
use super::{Channel, Found, Item, Query, Reading};
use crate::db::typeahead;
use crate::text::{Start, Typed, index_spelled};
use crate::{Error, ItemKind, Result, SourceKind};

/// Matches of each kind that go into the order.
const DEPTH: usize = 200;
/// Matches read at most when most of them are left out.
const MOST_READ: usize = 50_000;
/// Scores. The share of the words that are there in full, up to 1, is added to that of a title.
const WHOLE_TITLE: f64 = 4.0;
const TITLE: f64 = 2.0;

/// `named`: the name of the store in a search over several.
pub(super) fn find(
    reading: &mut Reading<'_>,
    query: &Query,
    named: Option<&str>,
) -> Result<Vec<Found>> {
    if !typeahead::is_on(reading.connection)? {
        let store = named.map_or("this store".to_owned(), |name| {
            format!("the store {name:?}")
        });
        return Err(Error::invalid(
            "query.mode",
            format!("{store} has no index for typeahead, build it with set_typeahead"),
        ));
    }
    let typed = Typed::new(&query.text, &reading.present.languages());
    let mut found = Vec::new();
    if typed.starts.is_empty()
        || !query.filter.allows_kind(ItemKind::Document)
            && !query.filter.allows_kind(ItemKind::Turn)
    {
        return Ok(found);
    }
    let depth = DEPTH.max(query.depth());

    let whole: Vec<String> = typed
        .titles
        .iter()
        .map(|title| format!("\"{title}\""))
        .collect();
    // A query with too many words is no title.
    if !whole.is_empty() {
        for source in newest(reading, &typed, &whole.join(" OR "), Part::Titles, depth)? {
            add_title(reading, &mut found, source, WHOLE_TITLE)?;
        }
    }
    for (share, source) in ranked(reading, &typed, Part::Titles, depth)? {
        add_title(reading, &mut found, source, TITLE + share)?;
    }
    for (share, passage) in ranked(reading, &typed, Part::Passages, depth)? {
        add(reading, &mut found, passage, share)?;
    }
    found.sort_by_key(|found| Reverse(found.item.time()));
    Ok(found)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// They have the ids of their sources, below zero.
    Titles,
    Passages,
}

/// What has every word, with the share of the words it has in full: the most of them first, then the newest.
fn ranked(
    reading: &Reading<'_>,
    typed: &Typed,
    part: Part,
    depth: usize,
) -> Result<Vec<(f64, i64)>> {
    let starts: Vec<String> = typed.starts.iter().map(Start::start).collect();
    let all = starts.join(" AND ");
    let mut in_full: HashMap<i64, usize> = HashMap::new();
    for id in newest(reading, typed, &all, part, depth)? {
        in_full.insert(id, 0);
    }
    let words = typed.starts.iter().chain(&typed.last);
    let count = words.clone().count();
    for word in words {
        let expression = format!("{} AND {all}", word.in_full());
        for id in newest(reading, typed, &expression, part, depth)? {
            *in_full.entry(id).or_default() += 1;
        }
    }
    let mut ranked: Vec<(usize, i64)> = in_full.into_iter().map(|(id, n)| (n, id)).collect();
    ranked.sort_by_key(|(n, id)| Reverse((*n, id.abs())));
    ranked.truncate(depth);
    let share = |(n, id)| (n as f64 / count as f64, id);
    Ok(ranked.into_iter().map(share).collect())
}

fn add_title(
    reading: &mut Reading<'_>,
    found: &mut Vec<Found>,
    entry: i64,
    score: f64,
) -> Result<()> {
    match shown_for(reading, -entry)? {
        Some(passage) => add(reading, found, passage, score),
        None => Ok(()),
    }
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

/// Ids of the entries that match, those stored last first, as far as the filter lets them through. The passages of a
/// source whose title has all the words are left out unless they have them too: the title stands for them.
fn newest(
    reading: &Reading<'_>,
    typed: &Typed,
    expression: &str,
    part: Part,
    limit: usize,
) -> Result<Vec<i64>> {
    let scope = reading.candidates.scope();
    let mut statement = reading.connection.prepare_cached(match part {
        Part::Titles => {
            "SELECT rowid FROM typeahead_fts WHERE typeahead_fts MATCH ?1 AND rowid < 0 ORDER BY rowid"
        }
        Part::Passages => {
            "SELECT rowid FROM typeahead_fts WHERE typeahead_fts MATCH ?1 AND rowid > 0 ORDER BY rowid DESC"
        }
    })?;
    let mut source_of = reading
        .connection
        .prepare_cached("SELECT source_id FROM passages WHERE id = ?1")?;
    let mut own_words = reading.connection.prepare_cached(
        "SELECT memoryd_spelled(coalesce(t.author, ''), p.text, '') FROM passages p \
         JOIN sources s ON s.id = p.source_id \
         LEFT JOIN turns t ON s.kind = 'conversation' AND t.source_id = p.source_id AND t.n = p.n \
         WHERE p.id = ?1",
    )?;
    let mut title_of = reading
        .connection
        .prepare_cached("SELECT coalesce(title, '') FROM sources WHERE id = ?1")?;
    let has_all = |words: &str| typed.starts.iter().all(|start| start.is_in(words));
    let mut titled: HashMap<i64, bool> = HashMap::new();
    let mut rows = statement.query([expression])?;
    let (mut found, mut read) = (Vec::new(), 0);
    while found.len() < limit
        && read < MOST_READ
        && let Some(row) = rows.next()?
    {
        read += 1;
        let id: i64 = row.get(0)?;
        if part == Part::Titles {
            if !scope.is_everything() && shown_for(reading, -id)?.is_none() {
                continue;
            }
        } else {
            let source: i64 = source_of.query_row([id], |row| row.get(0))?;
            if !scope.is_everything() && !scope.allows(source, id) {
                continue;
            }
            let is_titled = match titled.get(&source) {
                Some(known) => *known,
                None => {
                    let title: String = title_of.query_row([source], |row| row.get(0))?;
                    let is_titled = has_all(&index_spelled([title.as_str()]));
                    titled.insert(source, is_titled);
                    is_titled
                }
            };
            if is_titled && !has_all(&own_words.query_row([id], |row| row.get::<_, String>(0))?) {
                continue;
            }
        }
        found.push(id);
    }
    Ok(found)
}

/// The passage that stands for a source, as far as the filter lets one through: the start of a document, the last turn of a
/// conversation.
fn shown_for(reading: &Reading<'_>, source: i64) -> Result<Option<i64>> {
    let kind: String = reading
        .connection
        .prepare_cached("SELECT kind FROM sources WHERE id = ?1")?
        .query_row([source], |row| row.get(0))?;
    let scope = reading.candidates.scope();
    let kind = SourceKind::parse(&kind)?;
    match representative(reading.connection, source, kind)? {
        Some(passage) if !scope.allows(source, passage) => {}
        passage => return Ok(passage),
    }
    // Only single turns of a conversation are let through one by one.
    let mut statement = reading
        .connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1 ORDER BY n DESC, part")?;
    let mut rows = statement.query([source])?;
    while let Some(row) = rows.next()? {
        let passage = row.get(0)?;
        if scope.allows(source, passage) {
            return Ok(Some(passage));
        }
    }
    Ok(None)
}
