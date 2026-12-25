//! The text analysis as SQL functions, called by the view that feeds the text index.

use rusqlite::Connection;
use rusqlite::functions::{Context, FunctionFlags};

use super::meta;
use crate::text::{self, Choice, Written};

pub(super) fn register(connection: &Connection) -> rusqlite::Result<()> {
    // INNOCUOUS allows the use inside a view on connections that do not trust the schema.
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    connection.create_scalar_function("memoryd_words", 3, flags, |context| {
        Ok(text::index_words(
            argument(context, 0)?,
            written(context, 1)?,
        ))
    })?;
    connection.create_scalar_function("memoryd_body", 4, flags, |context| {
        let time: Option<i64> = context.get(1)?;
        Ok(text::index_body(
            argument(context, 0)?,
            time,
            written(context, 2)?,
        ))
    })?;
    connection.create_scalar_function("memoryd_hints", 4, flags, |context| {
        let hints = [argument(context, 0)?, argument(context, 1)?];
        Ok(text::index_hints(hints, written(context, 2)?))
    })?;
    connection.create_scalar_function("memoryd_spelled", 3, flags, |context| {
        Ok(text::index_spelled([
            argument(context, 0)?,
            argument(context, 1)?,
            argument(context, 2)?,
        ]))
    })?;
    connection.create_scalar_function("memoryd_title", 1, flags, |context| {
        Ok(text::index_title(argument(context, 0)?))
    })?;
    connection.create_scalar_function("memoryd_ends", 5, flags, |context| {
        let texts = [
            argument(context, 0)?,
            argument(context, 1)?,
            argument(context, 2)?,
        ];
        Ok(text::index_compounds(texts, written(context, 3)?))
    })?;
    connection.create_scalar_function("memoryd_identifiers", 3, flags, |context| {
        Ok(text::index_identifiers([
            argument(context, 0)?,
            argument(context, 1)?,
            argument(context, 2)?,
        ]))
    })
}

/// How a passage is written: what is noted about it, and else what the languages of the store say.
fn written(context: &Context<'_>, index: usize) -> rusqlite::Result<Written> {
    let noted = context.get::<Option<i64>>(index)?;
    Ok(match noted.and_then(Written::from_code) {
        Some(written) => written,
        None => Choice::new(&meta::parse_languages(argument(context, index + 1)?)).base(),
    })
}

fn argument<'a>(context: &'a Context<'_>, index: usize) -> rusqlite::Result<&'a str> {
    context
        .get_raw(index)
        .as_str()
        .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))
}
