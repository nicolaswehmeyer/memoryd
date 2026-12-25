use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::redact::Redaction;
use crate::text::Language;
use crate::{Error, Result};

/// How a store is opened.
///
/// Has no `serde` support, because a redaction hook is code.
#[derive(Clone, Debug)]
pub struct Options {
    /// Languages whose stemming and stop words apply. By default [`Language::Automatic`] alone: every passage is analysed in
    /// the language it is written in. A list of others is a restriction to these; what does not tell its language is then in
    /// the first one. With an empty list words are only found as they are written. Used when the file is created; an existing
    /// store keeps its own, see [`Store::set_languages`](crate::Store::set_languages).
    pub languages: Vec<Language>,
    /// What happens to secrets in text before it is stored.
    pub redaction: Redaction,
    /// How long a call waits for another process that is writing.
    pub busy_timeout: Duration,
    /// Whether [hints](crate::Hint) are part of the text to embed. [`Store::pending_vectors`](crate::Store::pending_vectors)
    /// then hands them out, and a passage whose hints change is pending again. Not recorded in the file, so everybody who
    /// writes hints or vectors has to open the store the same way. Off by default.
    pub embed_hints: bool,
    /// Whether a store from an older version is brought up to date when it is opened, which that version cannot undo or
    /// read afterwards. Without it opening such a store fails with [`Error::NeedsUpgrade`] and changes nothing, for a program
    /// that only reads. On by default. A store that does not exist is created either way.
    pub upgrade: bool,
    /// Sizes, weights and thresholds. Experimental, see [`Tuning`].
    pub tuning: Tuning,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            languages: vec![Language::Automatic],
            redaction: Redaction::Default,
            busy_timeout: Self::DEFAULT_BUSY_TIMEOUT,
            embed_hints: false,
            upgrade: true,
            tuning: Tuning::default(),
        }
    }
}

impl Options {
    /// The [`busy_timeout`](Self::busy_timeout) of [`Options::default`].
    pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(10);

    /// Default options with a custom redaction hook.
    pub fn with_redactor(redactor: impl crate::Redactor + 'static) -> Self {
        Self {
            redaction: Redaction::Custom(Arc::new(redactor)),
            ..Self::default()
        }
    }

    /// Sets [`languages`](Self::languages).
    pub fn languages(mut self, languages: impl Into<Vec<Language>>) -> Self {
        self.languages = languages.into();
        self
    }

    /// Sets [`redaction`](Self::redaction).
    pub fn redaction(mut self, redaction: Redaction) -> Self {
        self.redaction = redaction;
        self
    }

    /// Sets [`busy_timeout`](Self::busy_timeout).
    pub fn busy_timeout(mut self, timeout: Duration) -> Self {
        self.busy_timeout = timeout;
        self
    }

    /// Sets [`embed_hints`](Self::embed_hints).
    pub fn embed_hints(mut self, embed: bool) -> Self {
        self.embed_hints = embed;
        self
    }

    /// Sets [`upgrade`](Self::upgrade).
    pub fn upgrade(mut self, upgrade: bool) -> Self {
        self.upgrade = upgrade;
        self
    }

    /// Sets [`tuning`](Self::tuning).
    pub fn tuning(mut self, tuning: Tuning) -> Self {
        self.tuning = tuning;
        self
    }

    pub(crate) fn validate(&self) -> Result<()> {
        self.tuning.validate()
    }
}

/// Every constant that shapes splitting and ranking.
///
/// **Experimental.** Fields, their meaning and their defaults may change in any release; the promise of semantic
/// versioning does not cover them. Start from [`Tuning::default`] and assign single fields.
///
/// The defaults were tuned on the development halves of LongMemEval and LoCoMo and on the fixtures of this repository;
/// `docs/benchmarks.md` and `docs/decisions.md` have the values that were tried. The weights of titles and headings, `max_matches`,
/// `min_collection`, `candidates`, `candidates_per_source` and `graph_edges` were not part of that. Apart from the passage
/// sizes nothing here is stored in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct Tuning {
    /// Passage sizes. They decide which references a text gets, so they belong to the store: used when the file is
    /// created, while an existing store keeps its own, see
    /// [`Store::set_passage_sizes`](crate::Store::set_passage_sizes).
    pub passages: PassageSizes,
    /// Weight of a match by the column it is in.
    pub columns: ColumnWeights,
    /// How much repeating a word adds: the `k1` of BM25.
    pub saturation: f64,
    /// How much a match in a long passage counts less, from 0 to 1: the `b` of BM25 where passages are long.
    pub length_penalty: f64,
    /// Words that are added to the length of every passage before lengths are compared. In a store of short messages the
    /// length then matters less than in one of long texts. 0 compares the lengths as they are.
    pub length_prior: f64,
    /// A query term that occurs in more than this share of all passages is common. While a rarer one remains it is no
    /// [evidence](crate::Scores::evidence).
    pub common_term_share: f64,
    /// A common term still counts for the order of the passages when it has at most this many matches, because reading
    /// them costs next to nothing. With more it is dropped.
    pub common_matches: usize,
    /// At most this many query terms are scored; the rarest are kept.
    pub max_query_terms: usize,
    /// Bounds the work of one search in a large store. Terms are scored from the rarest on until their matches add up to
    /// this many. The others only add to passages that have one of these, as if mentioned once. The rarest term is always
    /// scored.
    pub max_matches: usize,
    /// A stem with at least this many characters also matches longer words that start with it. Shorter stems must match
    /// a whole word, because `car` as a prefix would also find `carbon`. `None` turns prefixes off.
    pub min_prefix_chars: Option<usize>,
    /// Finds `Mietvertrag` with `Vertrag`: the fewest characters of each part of a compound. `None` turns it off for the
    /// search. What it costs to store text in such a language stays, see `docs/benchmarks.md`.
    ///
    /// It applies to text in a language that writes compounds as one word, which are Danish, Dutch, German, Norwegian and
    /// Swedish, in a store with that language. A word is found as the first or the last part of a longer one if the rest
    /// of that one, without letters that join the parts, is a word too: one that occurs in the store or in the query. A
    /// compound of the query is found as two whole words in one passage.
    ///
    /// Limits: there is no dictionary, so a compound whose other part occurs nowhere on its own is not found by its parts,
    /// which is common in a small store. Two words that happen to make up a third are taken for its parts: `Zeitschrift`
    /// also finds a text with `Zeit` and `Schrift`. Which language a passage is in is told by its stop words. One without
    /// any has no compounds, unless the store has no other language.
    pub min_part_chars: Option<usize>,
    /// What a passage that only has a longer word starting with the stem counts, compared with one that has the stem
    /// itself, from 0 to 1. Applies to its rank and to its evidence.
    pub prefix_weight: f64,
    /// The same for a passage that only has the word as a part of a compound, or a compound as its two words, see
    /// [`min_part_chars`](Self::min_part_chars). More than a longer word that is no compound of it, and below
    /// [`inject_gate`](Self::inject_gate), so that a part of a word alone brings nothing up that nobody asked for.
    pub part_weight: f64,
    /// The evidence in a store with fewer passages is worked out as if it had this many. Without it a word that is in most memories of a new
    /// store, such as the name of the only user, would weigh nothing, and a question with that name and a word nobody
    /// has written yet would find nothing.
    pub min_collection: u64,
    /// The evidence a query can ask for: as much as this many of its rarest terms. A question of a few words has to be
    /// matched in its larger part, a pasted page only in a few rare words.
    pub evidence_terms: usize,
    /// Evidence from 0 to 1 a hit needs in [`Mode::Ask`](crate::Mode::Ask): the weight of the query terms the passage
    /// contains, compared with the weight of the [`evidence_terms`](Self::evidence_terms) rarest terms of the query.
    /// A query of one term gives 1, however large the store and however long the passage.
    pub ask_gate: f64,
    /// The same threshold for [`Mode::Inject`](crate::Mode::Inject).
    pub inject_gate: f64,
    /// The threshold for a short passage that has at least two terms of the query. A long one has some of the words of any
    /// question by chance, a short one hardly.
    pub inject_gate_short: f64,
    /// How many words a passage has at most to be a short one.
    pub short_passage: u64,
    /// How many different terms of the query a passage must contain in [`Mode::Inject`](crate::Mode::Inject). The default
    /// is 1, because the gate already keeps out unrelated questions and 2 loses answers to short ones. Raise it where
    /// messages of a single word reach the search and should not bring anything up.
    pub inject_min_terms: usize,
    /// Cosine similarity from which a vector alone is enough in [`Mode::Ask`](crate::Mode::Ask), where
    /// [`Query::min_similarity`](crate::Query::min_similarity) does not say. `None`: always.
    pub ask_similarity: Option<f64>,
    /// The same for [`Mode::Inject`](crate::Mode::Inject). `None`: the value the store has for its model, see
    /// [`Store::set_min_similarity`](crate::Store::set_min_similarity), and never if it has none.
    pub inject_similarity: Option<f64>,
    /// How many candidates each channel hands to the fusion, or as many as [`Query::limit`](crate::Query::limit) if that
    /// is more.
    pub candidates: usize,
    /// How many candidates of one channel may come from the same source, so that a long source cannot crowd out the
    /// others before the fusion, or as many as [`Query::per_source`](crate::Query::per_source) if that is more.
    pub candidates_per_source: usize,
    /// What a turn counts, compared with one of the author the query names, when it is by somebody else, from 0 to 1. In a
    /// conversation the same words are mostly about the one who says them. Applies when the query names exactly one author
    /// of what was found. 1 makes no difference.
    pub other_speakers: f64,
    /// How many of the strongest facts about each linked entity are followed to their passages, and how many are shown
    /// in the text of an entity hit.
    pub graph_edges: usize,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            passages: PassageSizes::default(),
            columns: ColumnWeights::default(),
            saturation: 0.9,
            length_penalty: 1.0,
            length_prior: 20.0,
            common_term_share: 0.25,
            common_matches: 2000,
            max_query_terms: 12,
            max_matches: 200_000,
            min_prefix_chars: Some(6),
            min_part_chars: Some(4),
            prefix_weight: 0.5,
            part_weight: 0.7,
            min_collection: 1000,
            evidence_terms: 6,
            ask_gate: 0.15,
            inject_gate: 0.75,
            inject_gate_short: 0.6,
            short_passage: 60,
            inject_min_terms: 1,
            ask_similarity: None,
            inject_similarity: None,
            candidates: 100,
            candidates_per_source: 10,
            other_speakers: 0.6,
            graph_edges: 8,
        }
    }
}

impl Tuning {
    fn validate(&self) -> Result<()> {
        self.passages.validate()?;
        let ColumnWeights {
            title,
            heading,
            body,
            exact,
            author,
            hints,
        } = self.columns;
        // FTS5 divides by a sum that includes the weighted frequency; a zero weight would score a match as nothing.
        if [title, heading, body, exact, author, hints]
            .iter()
            .any(|weight| !weight.is_finite() || *weight <= 0.0)
        {
            return Err(Error::invalid(
                "tuning.columns",
                "weights must be positive numbers",
            ));
        }
        if !(self.saturation >= 0.0 && self.saturation.is_finite())
            || !(0.0..=1.0).contains(&self.length_penalty)
        {
            return Err(Error::invalid(
                "tuning",
                "saturation must not be negative and length_penalty must be between 0 and 1",
            ));
        }
        if !(self.length_prior >= 0.0 && self.length_prior.is_finite()) {
            return Err(Error::invalid(
                "tuning.length_prior",
                "must be a number and not negative",
            ));
        }
        for (field, share) in [
            ("tuning.prefix_weight", self.prefix_weight),
            ("tuning.part_weight", self.part_weight),
            ("tuning.other_speakers", self.other_speakers),
        ] {
            if !(0.0..=1.0).contains(&share) {
                return Err(Error::invalid(field, "must be between 0 and 1"));
            }
        }
        if self.common_term_share.is_nan() {
            return Err(Error::invalid(
                "tuning.common_term_share",
                "must be a number",
            ));
        }
        for (field, gate) in [
            ("tuning.ask_gate", Some(self.ask_gate)),
            ("tuning.inject_gate", Some(self.inject_gate)),
            ("tuning.inject_gate_short", Some(self.inject_gate_short)),
            ("tuning.ask_similarity", self.ask_similarity),
            ("tuning.inject_similarity", self.inject_similarity),
        ] {
            if gate.is_some_and(f64::is_nan) {
                return Err(Error::invalid(field, "must be a number"));
            }
        }
        Ok(())
    }
}

/// Sizes of the passages text is split into, in Unicode scalar values. Needs
/// `tail <= target_min <= target_max <= max` and `target_max > 0`.
///
/// Experimental like [`Tuning`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PassageSizes {
    /// A section shorter than this shares a passage with a neighbour, and no split leaves less than this on a side.
    pub tail: usize,
    /// A split between two blocks leaves at least this much on both sides, unless `max` leaves no choice.
    pub target_min: usize,
    /// A longer stretch is split between blocks where that is possible.
    pub target_max: usize,
    /// No passage is longer. Longer paragraphs are split at sentences.
    pub max: usize,
}

impl Default for PassageSizes {
    fn default() -> Self {
        Self {
            tail: 200,
            target_min: 400,
            target_max: 900,
            max: 1300,
        }
    }
}

impl PassageSizes {
    pub(crate) fn validate(&self) -> Result<()> {
        let Self {
            tail,
            target_min,
            target_max,
            max,
        } = *self;
        if tail > target_min || target_min > target_max || target_max > max || target_max == 0 {
            return Err(Error::invalid(
                "tuning.passages",
                "needs tail <= target_min <= target_max <= max and target_max > 0",
            ));
        }
        Ok(())
    }
}

/// Weight of a match by the column of the text index it is in.
///
/// Experimental like [`Tuning`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColumnWeights {
    /// The title of the source.
    pub title: f64,
    /// The headings above the passage.
    pub heading: f64,
    /// The passage itself.
    pub body: f64,
    /// Identifiers as typed: paths, symbols, version numbers, error codes.
    pub exact: f64,
    /// The author of the turn. Only the order depends on it: the name of its author is no evidence for a turn.
    pub author: f64,
    /// The [hints](crate::Hint) of the caller.
    pub hints: f64,
}

impl Default for ColumnWeights {
    fn default() -> Self {
        Self {
            title: 4.0,
            heading: 3.0,
            body: 1.0,
            exact: 2.0,
            author: 1.0,
            hints: 1.0,
        }
    }
}
