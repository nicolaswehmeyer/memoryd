use memoryd::{Error, Result};
use napi_derive::napi;

use super::graph::Origin;

/// Words that help to find an item: synonyms, keywords, or the questions it answers, written by the application or by a
/// model.
///
/// They are searched like the text, in a column with a weight of its own, and count as evidence. No call returns them
/// as part of a hit, an item or a context; `Store.hint` and an export do. They do not count for the length of a text.
#[napi(object, object_to_js = false)]
pub struct Hint {
    /// A passage, a turn, or a source as a whole. What is said about a source counts for every passage of it, like its
    /// title.
    pub target: Origin,
    /// Any text; only its words matter. Redacted like other text. An empty one says that there is nothing to add, so
    /// that `pendingHints` does not list the item again.
    pub text: String,
}

impl TryFrom<Hint> for memoryd::Hint {
    type Error = Error;

    fn try_from(hint: Hint) -> Result<Self> {
        Ok(Self::new(hint.target.try_into()?, hint.text))
    }
}

/// A passage or a turn without hints of its own.
#[napi(object, object_from_js = false)]
pub struct PendingHint {
    /// The passage or turn.
    pub reference: String,
    /// Title of the source.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `; empty if there are none.
    pub heading: String,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage, or the whole turn.
    pub text: String,
}

impl From<memoryd::PendingHint> for PendingHint {
    fn from(pending: memoryd::PendingHint) -> Self {
        Self {
            reference: pending.reference.to_string(),
            title: pending.title,
            heading: pending.heading,
            role: pending.role,
            author: pending.author,
            text: pending.text,
        }
    }
}
