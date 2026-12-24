use rusqlite::Connection;

use super::edges::root;
use super::read::key_and_name;
use super::types::Mention;
use crate::text::{is_stop_word, name_words};
use crate::{Language, Result};

/// Longest name that is linked, in words. Every start in the text is looked up with every length up to this.
const MAX_NAME_WORDS: usize = 8;
/// Words of a text that are looked at, so that a pasted page does not cost thousands of lookups.
const MAX_TEXT_WORDS: usize = 512;

/// A mention with the row id of the entity.
pub(crate) struct Link {
    pub(crate) entity: i64,
    /// Bytes of the text that name it.
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Finds entity names in a text, the longest first, without overlaps.
pub(crate) fn links(
    connection: &Connection,
    text: &str,
    languages: &[Language],
) -> Result<Vec<Link>> {
    let mut words = name_words(text);
    words.truncate(MAX_TEXT_WORDS);
    let mut statement = connection.prepare_cached(
        "SELECT entity_id, name FROM names WHERE normalized = ?1 ORDER BY entity_id",
    )?;
    let mut links: Vec<Link> = Vec::new();
    let mut first = 0;
    while first < words.len() {
        let longest = MAX_NAME_WORDS.min(words.len() - first);
        let mut next = first + 1;
        for length in (1..=longest).rev() {
            let span = &words[first..first + length];
            let (start, end) = (words[first].start, words[first + length - 1].end);
            let normalized = span
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            // Names like Will or IT are also common words; they count only when written exactly like the name.
            let ambiguous = length == 1 && is_stop_word(&normalized, languages);
            let found = links.len();
            let mut rows = statement.query([&normalized])?;
            while let Some(row) = rows.next()? {
                if ambiguous && row.get::<_, String>(1)? != text[start..end] {
                    continue;
                }
                let entity = root(connection, row.get(0)?)?;
                if links[found..].iter().all(|link| link.entity != entity) {
                    links.push(Link { entity, start, end });
                }
            }
            if links.len() > found {
                next = first + length;
                break;
            }
        }
        first = next;
    }
    Ok(links)
}

pub(crate) fn mentions(
    connection: &Connection,
    text: &str,
    languages: &[Language],
) -> Result<Vec<Mention>> {
    links(connection, text, languages)?
        .into_iter()
        .map(|link| {
            let (entity, name) = key_and_name(connection, link.entity)?;
            let matched = &text[link.start..link.end];
            let start = text[..link.start].chars().count();
            Ok(Mention {
                entity,
                name,
                start,
                end: start + matched.chars().count(),
                text: matched.to_owned(),
            })
        })
        .collect()
}
