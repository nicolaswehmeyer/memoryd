//! What is good enough to return.

use rusqlite::Connection;

use super::lexical::{self, Evidence};
use super::{Channel, Found, Item, Mode, Query};
use crate::{Result, Tuning, vectors};

/// Decides what is good enough to return. Words in common are enough. A near vector and a fact that has to do with the
/// query are enough when somebody asked. In a strict search the vector must be as similar as the caller or the store
/// says, and the passage the fact was found in must also have words of the query.
pub(super) struct Gate<'a> {
    mode: Mode,
    min_evidence: f64,
    /// The same for a short passage with several terms, where that is less.
    short: Option<f64>,
    min_terms: u32,
    min_similarity: Option<f64>,
    min_confidence: Option<f64>,
    tuning: &'a Tuning,
}

impl<'a> Gate<'a> {
    pub(super) fn new(connection: &Connection, query: &Query, tuning: &'a Tuning) -> Result<Self> {
        let (evidence, terms, similarity) = match query.mode {
            Mode::Ask => {
                let similarity = tuning.ask_similarity.unwrap_or(f64::NEG_INFINITY);
                (tuning.ask_gate, 1, Some(similarity))
            }
            Mode::Inject | Mode::Typeahead => (
                tuning.inject_gate,
                tuning.inject_min_terms,
                match tuning.inject_similarity {
                    None => vectors::min_similarity(connection)?,
                    chosen => chosen,
                },
            ),
        };
        Ok(Self {
            mode: query.mode,
            min_evidence: query.min_evidence.unwrap_or(evidence),
            short: (query.mode == Mode::Inject && query.min_evidence.is_none())
                .then_some(tuning.inject_gate_short),
            min_terms: match query.min_evidence {
                Some(_) => 1,
                None => u32::try_from(terms).unwrap_or(u32::MAX),
            },
            min_similarity: query.min_similarity.or(similarity),
            min_confidence: query.min_confidence,
            tuning,
        })
    }

    /// The least evidence that makes a difference to any passage.
    pub(super) fn lowest_evidence(&self) -> f64 {
        self.min_evidence
            .min(self.tuning.ask_gate)
            .min(self.short.unwrap_or(f64::INFINITY))
    }

    pub(super) fn lets_through(
        &self,
        connection: &Connection,
        found: &Found,
        evidence: Option<Evidence>,
    ) -> Result<bool> {
        let is_sure = self
            .min_confidence
            .is_none_or(|min| found.scores.confidence.is_some_and(|found| found >= min));
        let is_similar = found
            .scores
            .similarity
            .zip(self.min_similarity)
            .is_some_and(|(similarity, min)| similarity >= min);
        let from_graph = found.channels.contains(&Channel::Graph)
            && (matches!(found.item, Item::Entity(_))
                || self.mode == Mode::Ask
                || evidence.is_some_and(|evidence| evidence.share >= self.tuning.ask_gate));
        Ok(is_sure && (is_similar || from_graph || self.has_words(connection, found, evidence)?))
    }

    fn has_words(
        &self,
        connection: &Connection,
        found: &Found,
        evidence: Option<Evidence>,
    ) -> Result<bool> {
        let Some(Evidence { share, terms }) = evidence.filter(|e| e.terms >= self.min_terms) else {
            return Ok(false);
        };
        if share >= self.min_evidence {
            return Ok(true);
        }
        match (self.short, &found.item) {
            (Some(short), Item::Passage(passage)) if share >= short && terms > 1 => {
                Ok(lexical::words(connection, passage.id)? <= self.tuning.short_passage)
            }
            _ => Ok(false),
        }
    }
}
