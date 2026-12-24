use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Error, Result};

/// A point in time in UTC with millisecond precision.
///
/// Written as RFC 3339, in text and through `serde`.
///
/// ```
/// use memoryd::Timestamp;
///
/// let time: Timestamp = "2026-03-01T09:30:00+01:00".parse()?;
/// assert_eq!(time.to_string(), "2026-03-01T08:30:00.000Z");
/// assert_eq!(Timestamp::from_millis(time.as_millis())?, time);
/// # Ok::<(), memoryd::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

/// RFC 3339 has four-digit years. A little less than that at both ends, so that every offset still fits: 0000-01-02 and
/// 9999-12-30T22:00:00Z.
const MIN_MILLIS: i64 = -62_167_132_800_000;
const MAX_MILLIS: i64 = 253_402_207_200_000;

impl Timestamp {
    /// The current time.
    pub fn now() -> Self {
        Self(
            jiff::Timestamp::now()
                .as_millisecond()
                .clamp(MIN_MILLIS, MAX_MILLIS),
        )
    }

    /// Milliseconds since 1970-01-01T00:00:00Z.
    ///
    /// Fails outside the years RFC 3339 can express.
    pub fn from_millis(millis: i64) -> Result<Self> {
        if (MIN_MILLIS..=MAX_MILLIS).contains(&millis) {
            Ok(Self(millis))
        } else {
            Err(Error::invalid(
                "timestamp",
                format!("{millis} ms is outside the years 0 to 9999"),
            ))
        }
    }

    /// Milliseconds since 1970-01-01T00:00:00Z.
    pub fn as_millis(self) -> i64 {
        self.0
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let time = jiff::Timestamp::from_millisecond(self.0).map_err(|_| fmt::Error)?;
        write!(f, "{time:.3}")
    }
}

impl FromStr for Timestamp {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let time: jiff::Timestamp = text.parse().map_err(|_| {
            Error::invalid(
                "timestamp",
                format!("{text:?} is not a time with an offset like 2026-03-02T09:00:00Z"),
            )
        })?;
        Self::from_millis(time.as_millisecond())
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_range_round_trips() {
        for millis in [MIN_MILLIS, -1, 0, 1, MAX_MILLIS] {
            let time = Timestamp::from_millis(millis).unwrap();
            assert_eq!(time.to_string().parse::<Timestamp>().unwrap(), time);
        }
        assert!(Timestamp::from_millis(i64::MIN).is_err());
        assert!(Timestamp::from_millis(MAX_MILLIS + 1).is_err());
        assert!("yesterday".parse::<Timestamp>().is_err());
    }
}
