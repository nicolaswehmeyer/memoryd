//! The plain data of the API as JavaScript objects.

pub mod graph;
pub mod hint;
pub mod item;
pub mod options;
pub mod search;
pub mod source;
pub mod vector;
pub mod worker;

use std::time::Duration;

use memoryd::{Error, Result};
use napi::bindgen_prelude::{Either, Null};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// JavaScript has one number type. Truncating or wrapping a wrong one would hide the mistake.
pub fn whole<T: TryFrom<u64>>(field: &'static str, value: f64) -> Result<T> {
    let whole = value.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&value);
    whole
        .then_some(value as u64)
        .and_then(|value| T::try_from(value).ok())
        .ok_or_else(|| Error::InvalidInput {
            field: field.into(),
            reason: format!("must be a whole number that is not negative, got {value}"),
        })
}

/// Replaces a default by the given whole number, if there is one.
fn set_whole<T: TryFrom<u64>>(
    target: &mut T,
    field: &'static str,
    value: Option<f64>,
) -> Result<()> {
    if let Some(value) = value {
        *target = whole(field, value)?;
    }
    Ok(())
}

/// Like `set_whole`, for a number that `null` turns off.
fn set_optional<T: TryFrom<u64>>(
    target: &mut Option<T>,
    field: &'static str,
    value: Option<Either<f64, Null>>,
) -> Result<()> {
    match value {
        None => {}
        Some(Either::A(value)) => *target = Some(whole(field, value)?),
        Some(Either::B(_)) => *target = None,
    }
    Ok(())
}

pub fn milliseconds(field: &'static str, value: f64) -> Result<Duration> {
    whole(field, value).map(Duration::from_millis)
}

/// Replaces a default by the given value, if there is one.
fn set<T>(target: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *target = value;
    }
}

pub fn limit(value: f64) -> Result<usize> {
    whole("limit", value)
}

pub fn all<T, U: From<T>>(items: Vec<T>) -> Vec<U> {
    items.into_iter().map(U::from).collect()
}

pub fn try_all<T, U: TryFrom<T, Error = Error>>(items: Vec<T>) -> Result<Vec<U>> {
    items.into_iter().map(U::try_from).collect()
}

/// The name of an enumeration, which is a string in JavaScript as it is in JSON.
fn name(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        // Only a value that is no plain enumeration gets here.
        _ => String::new(),
    }
}

fn names<T: Serialize>(values: &[T]) -> Vec<String> {
    values.iter().map(name).collect()
}

pub fn parse<T: DeserializeOwned>(field: &'static str, name: String) -> Result<T> {
    serde_json::from_value(Value::String(name)).map_err(|error| Error::InvalidInput {
        field: field.into(),
        reason: error.to_string(),
    })
}

/// The enumerations of the library can grow, but it is built together with this package.
#[cold]
fn unknown_variant() -> ! {
    unreachable!("the library has a variant this package was not adapted to")
}

fn strings(references: Vec<memoryd::Reference>) -> Vec<String> {
    references.iter().map(ToString::to_string).collect()
}
