//! How each passage is written. Noted in the file and not worked out again, because the entry of a passage can only be
//! removed from the text index by repeating it, and what comes before the passage may have changed since.

use rusqlite::{Connection, OptionalExtension, Params};

use super::{index, meta};
use crate::text::{Choice, Tongue, Tongues, Written};
use crate::{DetectedLanguage, Result};

/// In front of the code of the passages that are counted in a row of `meta`.
const COUNT: &str = "passages:";
/// Comes after every key that starts with it.
const AFTER_COUNT: &str = "passages;";

/// What tells how a passage is written, with its place in the source.
const TEXTS: &str = "SELECT id, source_id, position, title, heading, text, whole, own FROM (\
     SELECT p.id AS id, p.source_id AS source_id, p.position AS position, coalesce(s.title, '') AS title, \
     p.heading AS heading, p.text AS text, coalesce(whole.text, '') AS whole, coalesce(own.text, '') AS own \
     FROM passages p JOIN sources s ON s.id = p.source_id \
     LEFT JOIN hints whole ON whole.source_id = p.source_id AND whole.n = -1 \
     LEFT JOIN hints own ON p.part = 0 AND own.source_id = p.source_id AND own.n = p.n)";

pub(super) fn choice(connection: &Connection) -> Result<Choice> {
    Ok(Choice::new(&meta::languages(connection)?))
}

/// Finds out how the passages that `which` selects are written, and notes it. Nothing is noted yet about new ones.
pub(super) fn tell(
    connection: &Connection,
    choice: Choice,
    are_new: bool,
    which: &str,
    parameters: impl Params,
) -> Result<()> {
    if !choice.has_alternatives() {
        return Ok(());
    }
    let mut texts = connection.prepare_cached(&format!("{TEXTS} {which}"))?;
    let mut rows = texts.query(parameters)?;
    while let Some(row) = rows.next()? {
        let mut parts = [""; 5];
        for (index, part) in parts.iter_mut().enumerate() {
            *part = row
                .get_ref(index + 3)?
                .as_str()
                .map_err(rusqlite::Error::from)?;
        }
        let written = choice.written(&parts, || before(connection, row.get(1)?, row.get(2)?))?;
        let passage = row.get(0)?;
        if !are_new {
            forget(connection, passage)?;
        }
        if written != choice.base() {
            note(connection, passage, written)?;
        }
    }
    Ok(())
}

/// The tongue of the passage in front of a place, `None` for the first one and for one that nothing is noted about.
fn before(connection: &Connection, source: i64, position: i64) -> Result<Option<Tongue>> {
    let code: Option<Option<i64>> = connection
        .prepare_cached(
            "SELECT w.languages FROM passages p LEFT JOIN passage_languages w ON w.passage_id = p.id \
             WHERE p.source_id = ?1 AND p.position < ?2 ORDER BY p.position DESC LIMIT 1",
        )?
        .query_row([source, position], |row| row.get(0))
        .optional()?;
    let written = code.flatten().and_then(Written::from_code);
    Ok(written.map(|written| written.main))
}

/// Forgets how a passage is written, when it is deleted or may have changed.
pub(super) fn forget(connection: &Connection, passage: i64) -> Result<()> {
    let known: Option<i64> = connection
        .prepare_cached("DELETE FROM passage_languages WHERE passage_id = ?1 RETURNING languages")?
        .query_row([passage], |row| row.get(0))
        .optional()?;
    if let Some(known) = known {
        meta::add(connection, &format!("{COUNT}{known}"), -1)?;
    }
    Ok(())
}

fn note(connection: &Connection, passage: i64, written: Written) -> Result<()> {
    let code = written.code();
    connection
        .prepare_cached("INSERT INTO passage_languages (passage_id, languages) VALUES (?1, ?2)")?
        .execute([passage, code])?;
    meta::add(connection, &format!("{COUNT}{code}"), 1)
}

/// Forgets everything, before the whole index is built again.
pub(super) fn clear(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM passage_languages", [])?;
    connection.execute(
        "DELETE FROM meta WHERE key >= ?1 AND key < ?2",
        [COUNT, AFTER_COUNT],
    )?;
    Ok(())
}

/// How the passages of the store are written, each way with the number of its passages.
fn counts(connection: &Connection) -> Result<Vec<(Written, u64)>> {
    let mut counts = Vec::new();
    let mut statement = connection
        .prepare_cached("SELECT key, value FROM meta WHERE key >= ?1 AND key < ?2 ORDER BY key")?;
    let mut rows = statement.query([COUNT, AFTER_COUNT])?;
    let mut noted = 0;
    while let Some(row) = rows.next()? {
        let key: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let count = u64::try_from(count).unwrap_or(0);
        let code = key.strip_prefix(COUNT).and_then(|code| code.parse().ok());
        if let Some(written) = code.and_then(Written::from_code).filter(|_| count > 0) {
            counts.push((written, count));
            noted += count;
        }
    }
    let others = index::totals(connection)?.passages.saturating_sub(noted);
    if others > 0 || counts.is_empty() {
        counts.push((choice(connection)?.base(), others));
    }
    Ok(counts)
}

/// Every tongue of any passage. That of a store without passages is the one of what does not tell its language.
pub(crate) fn present(connection: &Connection) -> Result<Tongues> {
    let counts = counts(connection)?.into_iter();
    Ok(counts.fold(Tongues::default(), |all, (written, _)| {
        all.union(written.all)
    }))
}

/// The languages of the passages, the most frequent one first. A passage in two languages counts for both.
pub(crate) fn passages(connection: &Connection) -> Result<Vec<DetectedLanguage>> {
    let counts = counts(connection)?;
    let present = counts.iter().map(|(written, _)| written.all);
    let present = present.fold(Tongues::default(), Tongues::union);
    let detected = |tongue: Tongue| {
        let with = counts.iter().filter(|(w, _)| w.all.contains(tongue));
        DetectedLanguage {
            language: tongue.language(),
            passages: with.map(|(_, count)| count).sum(),
        }
    };
    let mut detected: Vec<_> = present.iter().map(detected).collect();
    detected.retain(|detected| detected.passages > 0);
    detected.sort_by_key(|detected| std::cmp::Reverse(detected.passages));
    Ok(detected)
}
