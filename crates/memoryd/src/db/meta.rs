//! Facts about the store as a whole, one row each.

use rusqlite::types::FromSql;
use rusqlite::{Connection, OptionalExtension, ToSql};

use crate::{Language, Result};

/// Schema version of the file.
pub(crate) const SCHEMA_VERSION: &str = "schema_version";
/// Language codes of the text index, separated by commas. The view `passage_index` reads this row.
pub(crate) const LANGUAGES: &str = "languages";
/// First number given to items of a new source: the highest `next_n` of any deleted source. It keeps references to a
/// deleted source from matching a new source with the same id, without remembering the id.
pub(crate) const FIRST_N: &str = "first_n";
/// Raised whenever a vector is removed or replaced, which tells caches to start over.
pub(crate) const VECTOR_REMOVALS: &str = "vector_removals";
/// Name of the embedding model; absent while there are no vectors.
pub(crate) const VECTOR_MODEL: &str = "vector_model";
/// Dimension of the vectors; absent while there are no vectors.
pub(crate) const VECTOR_DIMENSION: &str = "vector_dimension";

pub(crate) fn get<T: FromSql>(connection: &Connection, key: &str) -> Result<Option<T>> {
    let value = connection
        .prepare_cached("SELECT value FROM meta WHERE key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    Ok(value)
}

/// A number that starts at zero.
pub(crate) fn count(connection: &Connection, key: &str) -> Result<i64> {
    Ok(get(connection, key)?.unwrap_or(0))
}

pub(crate) fn set(connection: &Connection, key: &str, value: impl ToSql) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )?
        .execute(rusqlite::params![key, value])?;
    Ok(())
}

pub(crate) fn add(connection: &Connection, key: &str, delta: i64) -> Result<()> {
    set(connection, key, count(connection, key)? + delta)
}

pub(crate) fn remove(connection: &Connection, key: &str) -> Result<()> {
    connection
        .prepare_cached("DELETE FROM meta WHERE key = ?1")?
        .execute([key])?;
    Ok(())
}

pub(crate) fn languages(connection: &Connection) -> Result<Vec<Language>> {
    let codes: Option<String> = get(connection, LANGUAGES)?;
    Ok(parse_languages(&codes.unwrap_or_default()))
}

pub(crate) fn set_languages(connection: &Connection, languages: &[Language]) -> Result<()> {
    let mut codes: Vec<&str> = Vec::new();
    for language in languages {
        if !codes.contains(&language.code()) {
            codes.push(language.code());
        }
    }
    set(connection, LANGUAGES, codes.join(","))
}

pub(super) fn parse_languages(codes: &str) -> Vec<Language> {
    codes.split(',').filter_map(Language::from_code).collect()
}
