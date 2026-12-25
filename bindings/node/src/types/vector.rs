use memoryd::{Error, Result};
use napi_derive::napi;

use super::set_whole;
use crate::value::Vector;

/// The vector of one passage, from any embedding model.
#[napi(object, object_to_js = false)]
pub struct PassageVector {
    /// The passage or turn.
    pub reference: String,
    /// Which piece of a long turn; 0 for documents and short turns, and by default.
    pub part: Option<f64>,
    /// Only its direction is kept, because search uses the cosine. All zeros mean that the model has nothing to say
    /// about the passage: it is never found by similarity and no longer listed by `pendingVectors`.
    #[napi(ts_type = "Float32Array")]
    pub vector: Vector,
}

impl TryFrom<PassageVector> for memoryd::PassageVector {
    type Error = Error;

    fn try_from(vector: PassageVector) -> Result<Self> {
        let mut converted = Self::new(vector.reference.parse()?, vector.vector.0);
        set_whole(&mut converted.part, "vector.part", vector.part)?;
        Ok(converted)
    }
}

/// A passage without a vector, or with one that is out of date, with everything a caller may want to embed.
#[napi(object, object_from_js = false)]
pub struct PendingVector {
    /// The passage or turn.
    pub reference: String,
    /// Which piece of a long turn; 0 for documents and short turns.
    pub part: u32,
    /// Title of the source.
    pub title: Option<String>,
    /// Headings above the passage, joined by ` > `; empty if there are none.
    pub heading: String,
    /// Role, for a turn.
    pub role: Option<String>,
    /// Author, for a turn that has one.
    pub author: Option<String>,
    /// The passage.
    pub text: String,
    /// The hints of the source and of the item, if the store was opened with `Options.embedHints` and there are any.
    pub hints: Option<String>,
    /// The text to embed: the passage with what it does not say itself. A turn has its author in front, as in `Mira: I
    /// moved last week`, because questions name people and turns say "I". Any other passage has the title and the
    /// headings above it, without those that are in the passage itself. `hints` follow on a line of their own. Models
    /// that want an instruction in front of a passage get it before this text.
    pub text_to_embed: String,
}

impl From<memoryd::PendingVector> for PendingVector {
    fn from(pending: memoryd::PendingVector) -> Self {
        Self {
            text_to_embed: pending.text_to_embed(),
            reference: pending.reference.to_string(),
            part: pending.part,
            title: pending.title,
            heading: pending.heading,
            role: pending.role,
            author: pending.author,
            text: pending.text,
            hints: pending.hints,
        }
    }
}
