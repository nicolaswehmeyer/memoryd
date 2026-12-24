use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Error, Result};

/// A stable name for one stored item.
///
/// Written `doc:<source>#<n>`, `turn:<source>#<n>` or `entity:<id>`, in text and through `serde`. The number is given
/// once and never reused: when a document is replaced, unchanged passages keep theirs and new passages get new ones.
/// A reference to something that is gone is [`Error::NotFound`], never a different item.
///
/// This promise is about passages and turns. An entity has the id the caller chose: after a merge it leads to the entity
/// that was kept, and after [`delete_entity`](crate::Store::delete_entity) the id can be given to another one.
///
/// ```
/// use memoryd::Reference;
///
/// let reference: Reference = "doc:notes/retries.md#2".parse()?;
/// assert_eq!(reference, Reference::Document { source: "notes/retries.md".into(), n: 2 });
/// assert_eq!(reference.to_string(), "doc:notes/retries.md#2");
/// # Ok::<(), memoryd::Error>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Reference {
    /// A passage of a document.
    Document {
        /// The source id.
        source: String,
        /// The number of the passage within the source.
        n: u32,
    },
    /// A turn of a conversation.
    Turn {
        /// The source id.
        source: String,
        /// The number of the turn within the source.
        n: u32,
    },
    /// An entity of the knowledge graph.
    Entity {
        /// The entity id.
        id: String,
    },
}

impl Reference {
    /// The id of the source the item belongs to; `None` for an entity.
    pub fn source(&self) -> Option<&str> {
        match self {
            Self::Document { source, .. } | Self::Turn { source, .. } => Some(source),
            Self::Entity { .. } => None,
        }
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Document { source, n } => write!(f, "doc:{source}#{n}"),
            Self::Turn { source, n } => write!(f, "turn:{source}#{n}"),
            Self::Entity { id } => write!(f, "entity:{id}"),
        }
    }
}

impl FromStr for Reference {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        parse(text).ok_or_else(|| Error::InvalidReference(text.to_owned()))
    }
}

fn parse(text: &str) -> Option<Reference> {
    let (scheme, rest) = text.split_once(':')?;
    if scheme == "entity" {
        return (!rest.is_empty()).then(|| Reference::Entity {
            id: rest.to_owned(),
        });
    }
    // A source id may itself contain `#`; the number is what follows the last one.
    let (source, number) = rest.rsplit_once('#')?;
    let n: u32 = number.parse().ok()?;
    // Only the canonical spelling is accepted, so two different strings never name the same item.
    if source.is_empty() || n.to_string() != number {
        return None;
    }
    let source = source.to_owned();
    match scheme {
        "doc" => Some(Reference::Document { source, n }),
        "turn" => Some(Reference::Turn { source, n }),
        _ => None,
    }
}

impl Serialize for Reference {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Reference {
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
    fn unusual_ids_round_trip() {
        for text in [
            "doc:a#b#3",
            "turn:2026-01-01T10:00:00#0",
            "entity:person:mira#1",
        ] {
            assert_eq!(text.parse::<Reference>().unwrap().to_string(), text);
        }
    }

    #[test]
    fn other_spellings_are_rejected() {
        for text in [
            "", "doc:", "doc:a", "doc:a#", "doc:a#01", "doc:a#+1", "doc:a#-1", "doc:#1", "entity:",
            "note:a#1",
        ] {
            assert!(text.parse::<Reference>().is_err(), "{text:?}");
        }
    }
}
