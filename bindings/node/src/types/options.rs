use std::sync::Arc;

use memoryd::{Error, Language, Redaction, Result};
use napi::bindgen_prelude::{Either, Null};
use napi_derive::napi;

use super::{milliseconds, parse, set, set_optional, set_whole};
use crate::redactor::{JsRedactor, RedactFunction};

/// How a store is opened. What is left out has the default of the library.
#[napi(object, object_to_js = false)]
#[derive(Default)]
pub struct Options {
    /// Languages whose stemming and stop words apply. By default `['auto']`: every passage is analysed in the language it is
    /// written in. A list of others is a restriction to these; what does not tell its language is then in the first one. With
    /// an empty list there is no stemming. Used when the file is created; an existing store keeps its own, see
    /// `setLanguages`.
    #[napi(ts_type = "Array<Language>")]
    pub languages: Option<Vec<String>>,
    /// What happens to secrets in text before it is stored. `'default'` replaces common secret formats: provider key
    /// prefixes, private key blocks, JSON Web Tokens, bearer tokens, credentials in URLs and values after names like
    /// `api_key`. `'off'` stores text as given. A function returns the text to store and should be idempotent, because
    /// importing an export runs it again.
    ///
    /// A function runs on the event loop while the write waits for it, so a store opened with one refuses the `Sync`
    /// form of every write that has something to redact. It can use the store itself, and what it writes is passed to
    /// it as well. What it throws rejects the promise of the write, and nothing is stored.
    #[napi(ts_type = "'default' | 'off' | ((text: string) => string)")]
    pub redaction: Option<Either<String, RedactFunction>>,
    /// How long a call waits for another process that is writing, in milliseconds.
    pub busy_timeout: Option<f64>,
    /// Whether hints are part of the text to embed. `pendingVectors` then hands them out, and a passage whose hints
    /// change is pending again. Not recorded in the file, so everybody who writes hints or vectors has to open the
    /// store the same way. Off by default.
    pub embed_hints: Option<bool>,
    /// Whether a store from an older version is brought up to date when it is opened, which that version cannot undo or
    /// read afterwards. With `false` opening such a store fails with `NEEDS_UPGRADE` and changes nothing, for a program
    /// that only reads. On by default. A store that does not exist is created either way.
    pub upgrade: Option<bool>,
    /// Sizes, weights and thresholds. Experimental.
    pub tuning: Option<Tuning>,
}

impl TryFrom<Options> for memoryd::Options {
    type Error = Error;

    fn try_from(options: Options) -> Result<Self> {
        let mut converted = Self::default();
        if let Some(codes) = options.languages {
            converted.languages = languages(codes)?;
        }
        converted.redaction = match options.redaction {
            None => Redaction::Default,
            Some(Either::A(name)) => match name.as_str() {
                "default" => Redaction::Default,
                "off" => Redaction::Off,
                _ => {
                    return Err(Error::InvalidInput {
                        field: "redaction".into(),
                        reason: format!("{name:?} is neither \"default\" nor \"off\""),
                    });
                }
            },
            Some(Either::B(function)) => Redaction::Custom(Arc::new(JsRedactor(function))),
        };
        if let Some(timeout) = options.busy_timeout {
            converted.busy_timeout = milliseconds("busy_timeout", timeout)?;
        }
        set(&mut converted.embed_hints, options.embed_hints);
        set(&mut converted.upgrade, options.upgrade);
        if let Some(tuning) = options.tuning {
            converted.tuning = tuning.try_into()?;
        }
        Ok(converted)
    }
}

pub fn languages(codes: Vec<String>) -> Result<Vec<Language>> {
    codes
        .into_iter()
        .map(|code| parse("languages", code))
        .collect()
}

/// Every constant that shapes splitting and ranking. What is left out has the default of the library. The values and
/// how they were chosen are in
/// [docs/benchmarks.md](https://github.com/nicolaswehmeyer/memoryd/blob/main/docs/benchmarks.md).
///
/// Experimental: fields, their meaning and their defaults may change in any release. Apart from the passage sizes
/// nothing here is stored in the file.
#[napi(object, object_to_js = false)]
pub struct Tuning {
    /// Passage sizes. Used when the file is created; an existing store keeps its own, see `setPassageSizes`.
    pub passages: Option<PassageSizes>,
    /// Weight of a match by the column it is in.
    pub columns: Option<ColumnWeights>,
    /// How much repeating a word adds: the `k1` of BM25.
    pub saturation: Option<f64>,
    /// How much a match in a long passage counts less, from 0 to 1: the `b` of BM25.
    pub length_penalty: Option<f64>,
    /// Words that are added to the length of every passage before lengths are compared, so that the length matters less
    /// in a store of short messages.
    pub length_prior: Option<f64>,
    /// A query term that occurs in more than this share of all passages is common: while a rarer one remains it is no
    /// evidence.
    pub common_term_share: Option<f64>,
    /// A common term still counts for the order of the passages when it has at most this many matches.
    pub common_matches: Option<f64>,
    /// At most this many query terms are scored; the rarest are kept.
    pub max_query_terms: Option<f64>,
    /// Bounds the work of one search in a large store: terms are scored from the rarest on until their matches add up
    /// to this many.
    pub max_matches: Option<f64>,
    /// A stem with at least this many characters also matches longer words that start with it. `null` turns prefixes
    /// off.
    #[napi(ts_type = "number | null")]
    pub min_prefix_chars: Option<Either<f64, Null>>,
    /// Finds `Mietvertrag` with `Vertrag`: the fewest characters of each part of a compound. `null` turns it off. It
    /// applies to text in a language that writes compounds as one word, which are Danish, Dutch, German, Norwegian and
    /// Swedish, in a store with that language. The other part has to be a word of the store or of the query as well,
    /// without letters that join the two. A compound of the query is found as two whole words in one passage.
    #[napi(ts_type = "number | null")]
    pub min_part_chars: Option<Either<f64, Null>>,
    /// What a passage that only has a longer word starting with the stem counts, compared with one that has the stem
    /// itself, from 0 to 1.
    pub prefix_weight: Option<f64>,
    /// The same for a passage that only has the word as a part of a compound, or a compound as its two words.
    pub part_weight: Option<f64>,
    /// The evidence in a store with fewer passages is worked out as if it had this many.
    pub min_collection: Option<f64>,
    /// The evidence a query can ask for: as much as this many of its rarest terms.
    pub evidence_terms: Option<f64>,
    /// Evidence from 0 to 1 a hit needs in mode `'ask'`, see `Scores.evidence`.
    pub ask_gate: Option<f64>,
    /// The same threshold for mode `'inject'`.
    pub inject_gate: Option<f64>,
    /// The threshold for a short passage that has at least two terms of the query. A long one has some of the words of
    /// any question by chance, a short one hardly.
    pub inject_gate_short: Option<f64>,
    /// How many words a passage has at most to be a short one.
    pub short_passage: Option<f64>,
    /// How many different terms of the query a passage must contain in mode `'inject'`.
    pub inject_min_terms: Option<f64>,
    /// Cosine similarity from which a vector alone is enough in mode `'ask'`, where `Query.minSimilarity` does not say.
    /// Without it every similarity is.
    pub ask_similarity: Option<f64>,
    /// The same for mode `'inject'`. Without it the value of `setMinSimilarity`, and never if there is none.
    pub inject_similarity: Option<f64>,
    /// What a turn counts, compared with one of the author the query names, when it is by somebody else, from 0 to 1.
    /// Applies when the query names exactly one author of what was found. 1 makes no difference.
    pub other_speakers: Option<f64>,
    /// How many candidates each channel hands to the fusion, or as many as `Query.limit` if that is more.
    pub candidates: Option<f64>,
    /// How many candidates of one channel may come from the same source, or as many as `Query.perSource` if that is
    /// more.
    pub candidates_per_source: Option<f64>,
    /// How many of the strongest facts about each linked entity are followed to their passages, and how many are shown
    /// in the text of an entity hit.
    pub graph_edges: Option<f64>,
}

impl TryFrom<Tuning> for memoryd::Tuning {
    type Error = Error;

    fn try_from(tuning: Tuning) -> Result<Self> {
        let mut t = Self::default();
        if let Some(passages) = tuning.passages {
            t.passages = passages.try_into()?;
        }
        if let Some(columns) = tuning.columns {
            t.columns = columns.into();
        }
        set(&mut t.saturation, tuning.saturation);
        set(&mut t.length_penalty, tuning.length_penalty);
        set(&mut t.length_prior, tuning.length_prior);
        set(&mut t.common_term_share, tuning.common_term_share);
        set_whole(
            &mut t.common_matches,
            "tuning.common_matches",
            tuning.common_matches,
        )?;
        set_whole(
            &mut t.max_query_terms,
            "tuning.max_query_terms",
            tuning.max_query_terms,
        )?;
        set_whole(&mut t.max_matches, "tuning.max_matches", tuning.max_matches)?;
        set_optional(
            &mut t.min_prefix_chars,
            "tuning.min_prefix_chars",
            tuning.min_prefix_chars,
        )?;
        set_optional(
            &mut t.min_part_chars,
            "tuning.min_part_chars",
            tuning.min_part_chars,
        )?;
        set(&mut t.prefix_weight, tuning.prefix_weight);
        set(&mut t.part_weight, tuning.part_weight);
        set_whole(
            &mut t.evidence_terms,
            "tuning.evidence_terms",
            tuning.evidence_terms,
        )?;
        set_whole(
            &mut t.inject_min_terms,
            "tuning.inject_min_terms",
            tuning.inject_min_terms,
        )?;
        set_whole(
            &mut t.min_collection,
            "tuning.min_collection",
            tuning.min_collection,
        )?;
        set(&mut t.ask_gate, tuning.ask_gate);
        set(&mut t.inject_gate, tuning.inject_gate);
        set(&mut t.inject_gate_short, tuning.inject_gate_short);
        set_whole(
            &mut t.short_passage,
            "tuning.short_passage",
            tuning.short_passage,
        )?;
        t.ask_similarity = tuning.ask_similarity;
        t.inject_similarity = tuning.inject_similarity;
        set(&mut t.other_speakers, tuning.other_speakers);
        set_whole(&mut t.candidates, "tuning.candidates", tuning.candidates)?;
        set_whole(
            &mut t.candidates_per_source,
            "tuning.candidates_per_source",
            tuning.candidates_per_source,
        )?;
        set_whole(&mut t.graph_edges, "tuning.graph_edges", tuning.graph_edges)?;
        Ok(t)
    }
}

/// Sizes of the passages text is split into, in Unicode code points. Needs `tail <= targetMin <= targetMax <= max` and
/// `targetMax > 0`. Experimental like `Tuning`.
#[napi(object)]
pub struct PassageSizes {
    /// A section shorter than this shares a passage with a neighbour, and no split leaves less than this on a side.
    pub tail: Option<f64>,
    /// A split between two blocks leaves at least this much on both sides, unless `max` leaves no choice.
    pub target_min: Option<f64>,
    /// A longer stretch is split between blocks where that is possible.
    pub target_max: Option<f64>,
    /// No passage is longer. Longer paragraphs are split at sentences.
    pub max: Option<f64>,
}

impl From<memoryd::PassageSizes> for PassageSizes {
    fn from(sizes: memoryd::PassageSizes) -> Self {
        Self {
            tail: Some(sizes.tail as f64),
            target_min: Some(sizes.target_min as f64),
            target_max: Some(sizes.target_max as f64),
            max: Some(sizes.max as f64),
        }
    }
}

impl TryFrom<PassageSizes> for memoryd::PassageSizes {
    type Error = Error;

    fn try_from(sizes: PassageSizes) -> Result<Self> {
        let mut s = Self::default();
        set_whole(&mut s.tail, "tuning.passages.tail", sizes.tail)?;
        set_whole(
            &mut s.target_min,
            "tuning.passages.target_min",
            sizes.target_min,
        )?;
        set_whole(
            &mut s.target_max,
            "tuning.passages.target_max",
            sizes.target_max,
        )?;
        set_whole(&mut s.max, "tuning.passages.max", sizes.max)?;
        Ok(s)
    }
}

/// Weight of a match by the column of the text index it is in.
#[napi(object, object_to_js = false)]
pub struct ColumnWeights {
    /// The title of the source.
    pub title: Option<f64>,
    /// The headings above the passage.
    pub heading: Option<f64>,
    /// The passage itself.
    pub body: Option<f64>,
    /// Identifiers as typed: paths, symbols, version numbers, error codes.
    pub exact: Option<f64>,
    /// The author of the turn. Only the order depends on it.
    pub author: Option<f64>,
    /// The hints of the caller.
    pub hints: Option<f64>,
}

impl From<ColumnWeights> for memoryd::ColumnWeights {
    fn from(weights: ColumnWeights) -> Self {
        let mut w = Self::default();
        set(&mut w.title, weights.title);
        set(&mut w.heading, weights.heading);
        set(&mut w.body, weights.body);
        set(&mut w.exact, weights.exact);
        set(&mut w.author, weights.author);
        set(&mut w.hints, weights.hints);
        w
    }
}
