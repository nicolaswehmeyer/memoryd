//! What the benchmarks have in common: histories of conversations and questions about them.

use clap::ValueEnum;
use memoryd::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Group of a question that the history does not answer.
pub const UNANSWERABLE: &str = "unanswerable";

pub struct Dataset {
    pub name: &'static str,
    pub instances: Vec<Instance>,
    /// Evidence labels that name no turn of the history.
    pub unresolved_evidence: usize,
}

impl Dataset {
    /// Drops the questions of the other half, and the histories nothing is asked about.
    pub fn keep(&mut self, half: Split) {
        for instance in &mut self.instances {
            instance
                .questions
                .retain(|question| Split::of(&question.id) == half);
        }
        self.instances
            .retain(|instance| !instance.questions.is_empty());
    }
}

/// One history, stored in a store of its own, and the questions about it.
pub struct Instance {
    pub id: String,
    pub sessions: Vec<Session>,
    pub questions: Vec<Question>,
    /// Whether the authors of the turns are names a question can mention.
    pub named_speakers: bool,
}

pub struct Session {
    pub time: Timestamp,
    pub turns: Vec<BenchTurn>,
}

pub struct BenchTurn {
    pub role: String,
    pub author: Option<String>,
    pub text: String,
}

/// Position of a turn: session and turn within it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TurnId {
    pub session: usize,
    pub turn: usize,
}

pub struct Question {
    pub id: String,
    pub kind: String,
    pub text: String,
    /// The answer the benchmark expects.
    pub answer: String,
    /// When it is asked.
    pub time: Timestamp,
    pub answerable: bool,
    /// Turns with the evidence, sorted. Empty when the benchmark does not evaluate retrieval for the question.
    pub gold_turns: Vec<TurnId>,
    /// Sessions with the evidence, sorted.
    pub gold_sessions: Vec<usize>,
}

/// An answer as text. The datasets have numbers among them.
pub fn plain(answer: &Value) -> String {
    match answer {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// The half of the questions a question belongs to.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    Development,
    Test,
}

impl Split {
    /// By the first bit of the SHA-256 of the id. The unanswerable variant of a LongMemEval question, marked `_abs`,
    /// is about the same facts as the original and goes to the same half.
    pub fn of(question: &str) -> Self {
        let id = question.strip_suffix("_abs").unwrap_or(question);
        if Sha256::digest(id.as_bytes())[0] < 128 {
            Self::Development
        } else {
            Self::Test
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_split_is_fixed_and_keeps_variants_together() {
        // SHA-256 of "a" starts with ca, that of "b" with 3e.
        assert_eq!(Split::of("a"), Split::Test);
        assert_eq!(Split::of("b"), Split::Development);
        assert_eq!(Split::of("a_abs"), Split::Test);
    }
}
