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

/// A passage without a vector, with everything a caller may want to embed.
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
    /// The passage.
    pub text: String,
}

impl From<memoryd::PendingVector> for PendingVector {
    fn from(pending: memoryd::PendingVector) -> Self {
        Self {
            reference: pending.reference.to_string(),
            part: pending.part,
            title: pending.title,
            heading: pending.heading,
            text: pending.text,
        }
    }
}
