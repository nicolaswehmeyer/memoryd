//! The text analysis as SQL functions, called by the view that feeds the text index.

use rusqlite::Connection;
use rusqlite::functions::{Context, FunctionFlags};

use super::meta;
use crate::text;

pub(super) fn register(connection: &Connection) -> rusqlite::Result<()> {
    // INNOCUOUS allows the use inside a view on connections that do not trust the schema.
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_INNOCUOUS;
    connection.create_scalar_function("memoryd_words", 2, flags, |context| {
        let languages = meta::parse_languages(argument(context, 1)?);
        Ok(text::index_words(argument(context, 0)?, &languages))
    })?;
    connection.create_scalar_function("memoryd_body", 3, flags, |context| {
        let languages = meta::parse_languages(argument(context, 2)?);
        let time: Option<i64> = context.get(1)?;
        Ok(text::index_body(argument(context, 0)?, time, &languages))
    })?;
    connection.create_scalar_function("memoryd_hints", 3, flags, |context| {
        let languages = meta::parse_languages(argument(context, 2)?);
        let hints = [argument(context, 0)?, argument(context, 1)?];
        Ok(text::index_hints(hints, &languages))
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
    connection.create_scalar_function("memoryd_ends", 4, flags, |context| {
        let languages = meta::parse_languages(argument(context, 3)?);
        let texts = [
            argument(context, 0)?,
            argument(context, 1)?,
            argument(context, 2)?,
        ];
        Ok(text::index_compounds(texts, &languages))
    })?;
    connection.create_scalar_function("memoryd_identifiers", 3, flags, |context| {
        Ok(text::index_identifiers([
            argument(context, 0)?,
            argument(context, 1)?,
            argument(context, 2)?,
        ]))
    })
}

fn argument<'a>(context: &'a Context<'_>, index: usize) -> rusqlite::Result<&'a str> {
    context
        .get_raw(index)
        .as_str()
        .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))
}
