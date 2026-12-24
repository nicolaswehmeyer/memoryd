//! `datetime` objects. The difference to the epoch is used, because `timestamp()` is a rounded float.

use memoryd::Timestamp;
use pyo3::prelude::*;
use pyo3::types::{PyDateTime, PyDelta, PyTzInfo};

use crate::error::{exception, invalid};

const MILLIS_PER_DAY: i64 = 86_400_000;

fn epoch(py: Python<'_>) -> PyResult<Bound<'_, PyDateTime>> {
    let utc = PyTzInfo::utc(py)?;
    PyDateTime::new(py, 1970, 1, 1, 0, 0, 0, 0, Some(&utc))
}

pub fn to_python(py: Python<'_>, time: Timestamp) -> PyResult<Bound<'_, PyAny>> {
    let millis = time.as_millis();
    // Both parts fit: a timestamp has a year of four digits.
    let days = millis.div_euclid(MILLIS_PER_DAY) as i32;
    let rest = millis.rem_euclid(MILLIS_PER_DAY) as i32;
    let delta = PyDelta::new(py, days, rest / 1000, rest % 1000 * 1000, true)?;
    epoch(py)?.add(delta)
}

pub fn from_python(value: &Bound<'_, PyAny>) -> PyResult<Timestamp> {
    let py = value.py();
    let time = value.cast::<PyDateTime>()?;
    if time.call_method0("utcoffset")?.is_none() {
        return Err(invalid(
            py,
            "timestamp",
            "a datetime needs a time zone, for example datetime.now(timezone.utc)",
        ));
    }
    let millisecond = PyDelta::new(py, 0, 0, 1000, true)?;
    let millis: i64 = time.sub(epoch(py)?)?.floor_div(millisecond)?.extract()?;
    Timestamp::from_millis(millis).map_err(|error| exception(py, error))
}
