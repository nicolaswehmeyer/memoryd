//! Reading arguments and input files.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use clap::builder::{PossibleValuesParser, TypedValueParser};
use memoryd::{Origin, Reference, Timestamp};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::failure::{Failure, describe};

/// An input that is a file, or stdin when the path is `-`.
pub struct Input {
    pub name: String,
    pub reader: Box<dyn BufRead>,
}

impl Input {
    pub fn open(path: &Path) -> Result<Self, Failure> {
        if path == Path::new("-") {
            return Ok(Self::stdin());
        }
        let name = path.display().to_string();
        match File::open(path) {
            Ok(file) => Ok(Self {
                name,
                reader: Box::new(BufReader::new(file)),
            }),
            Err(error) => Err(Failure::file(name, &error)),
        }
    }

    pub fn stdin() -> Self {
        Self {
            name: "stdin".to_owned(),
            reader: Box::new(io::stdin().lock()),
        }
    }

    /// Every line as a JSON object. Blank lines are skipped.
    pub fn json_lines<T: DeserializeOwned>(self) -> Result<Vec<T>, Failure> {
        let mut values = Vec::new();
        for (index, line) in self.reader.lines().enumerate() {
            let line = line.map_err(|error| Failure::file(&self.name, &error))?;
            if line.trim().is_empty() {
                continue;
            }
            let value = parse_object(&line).map_err(|reason| {
                Failure::Failed(format!("{}, line {}: {reason}", self.name, index + 1))
            })?;
            values.push(value);
        }
        Ok(values)
    }
}

/// Reads one line that has to be a JSON object, or says what is wrong with it.
fn parse_object<T: DeserializeOwned>(line: &str) -> Result<T, String> {
    if !line.trim_start().starts_with('{') {
        return Err("not a JSON object".to_owned());
    }
    serde_json::from_str(line).map_err(|error| {
        let reason = error.to_string();
        // serde_json counts lines within this one, so its position would mislead.
        let reason = reason.split(" at line ").next().unwrap_or_default();
        if error.is_data() {
            reason.to_owned()
        } else {
            format!("not valid JSON: {reason} at column {}", error.column())
        }
    })
}

/// An RFC 3339 time, or a date for its start in UTC.
pub fn time(text: &str) -> Result<Timestamp, String> {
    let is_date = text.len() == "2026-03-01".len();
    let time = if is_date {
        format!("{text}T00:00:00Z").parse()
    } else {
        text.parse()
    };
    time.map_err(|_| {
        format!("{text:?} is not a date like 2026-03-01 or a time like 2026-03-01T09:30:00Z")
    })
}

pub fn reference(text: &str) -> Result<Reference, String> {
    text.parse().map_err(|error| describe(&error))
}

/// A reference to an item, or else the id of a source.
pub fn origin(text: &str) -> Origin {
    match text.parse() {
        Ok(reference @ (Reference::Document { .. } | Reference::Turn { .. })) => {
            Origin::Item(reference)
        }
        _ => Origin::Source(text.to_owned()),
    }
}

/// `NAME=FILE` for another store.
pub fn named_store(text: &str) -> Result<(String, PathBuf), String> {
    let (name, path) = text
        .split_once('=')
        .filter(|(name, path)| !name.is_empty() && !path.is_empty())
        .ok_or_else(|| format!("{text:?} is not of the form NAME=FILE"))?;
    Ok((name.to_owned(), path.into()))
}

/// `KEY=VALUE`, where the value is JSON, or a text that needs no quotes when it is not.
pub fn metadata(text: &str) -> Result<(String, Value), String> {
    let (key, value) = text
        .split_once('=')
        .ok_or_else(|| format!("{text:?} is not of the form KEY=VALUE"))?;
    let value = serde_json::from_str(value).unwrap_or_else(|_| value.into());
    Ok((key.to_owned(), value))
}

/// Parses one of the names a library enum has in JSON.
pub fn one_of<T>(names: &'static [&'static str]) -> impl TypedValueParser<Value = T>
where
    T: DeserializeOwned + Clone + Send + Sync + 'static,
{
    PossibleValuesParser::new(names).try_map(|name| serde_json::from_value(name.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_its_start_in_utc() {
        assert_eq!(
            time("2026-03-01").unwrap(),
            time("2026-03-01T00:00:00Z").unwrap()
        );
        assert!(time("2026-13-01").is_err());
        assert!(time("yesterday!").is_err());
    }

    #[test]
    fn metadata_is_json_or_a_plain_text() {
        let parsed = |text| metadata(text).unwrap().1;
        assert_eq!(parsed("n=7"), 7);
        assert_eq!(parsed("a=b=c"), "b=c");
        assert_eq!(parsed("a=\"7\""), "7");
        assert_eq!(parsed("done=true"), true);
        assert!(metadata("a").is_err());
    }

    #[test]
    fn an_origin_is_a_reference_or_a_source_id() {
        assert!(matches!(origin("doc:a.md#0"), Origin::Item(_)));
        assert!(matches!(origin("a.md"), Origin::Source(_)));
        assert!(matches!(origin("entity:mira"), Origin::Source(_)));
    }
}
