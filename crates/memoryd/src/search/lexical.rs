//! The lexical channel: BM25 with an evidence scale that means the same in every store.
//!
//! FTS5 computes BM25, but with fixed parameters and with an inverse document frequency that depends on the size of the
//! store and drops to nothing for a word that occurs in half of the passages. So every term is searched on its own, the
//! weighted number of its matches is worked out from the score FTS5 gives, and the formula is evaluated here:
//!
//! ```text
//! evidence(passage) = sum over terms: idf(df) * frequency(term, passage) / idf(1)
//! idf(df)           = ln(1 + (N - df + 0.5) / (df + 0.5)),  N = max(passages, min_collection)
//! frequency         = f * (k1 + 1) / (f + k1 * (1 - b + b * length / average length))
//! ```
//!
//! `f` counts the matches weighted by column, `k1` is [`Tuning::saturation`] and `b` is [`Tuning::length_penalty`]. A
//! word that occurs in no other passage, and once in the body of a passage of average length, gives an evidence of 1.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::db::index;
use crate::text::{Term, query_terms};
use crate::{Language, Result, Tuning};

/// The parameters that are compiled into the `bm25()` of FTS5.
const FTS5_K1: f64 = 1.2;
const FTS5_B: f64 = 0.75;
/// The lowest inverse document frequency it uses.
const FTS5_MIN_IDF: f64 = 1e-6;

/// Evidence by passage for every passage that contains a term of the query.
pub(super) fn evidence(
    connection: &Connection,
    text: &str,
    languages: &[Language],
    tuning: &Tuning,
) -> Result<HashMap<i64, f64>> {
    let totals = index::totals(connection)?;
    let scoring = Scoring {
        passages: totals.passages as f64,
        average_length: totals.tokens as f64 / totals.passages.max(1) as f64,
        collection: totals.passages.max(tuning.min_collection) as f64,
        tuning,
    };
    let terms = query_terms(text, languages, tuning.min_prefix_chars);
    let mut evidence = HashMap::new();
    for term in scoring.select(connection, terms)? {
        let frequencies = scoring.frequencies(connection, &term)?;
        let share = scoring.idf(frequencies.len() as f64) / scoring.idf(1.0);
        for (passage, frequency) in frequencies {
            *evidence.entry(passage).or_insert(0.0) += share * frequency;
        }
    }
    Ok(evidence)
}

struct Scoring<'a> {
    passages: f64,
    average_length: f64,
    /// Size of the store for the inverse document frequency.
    collection: f64,
    tuning: &'a Tuning,
}

impl Scoring<'_> {
    /// The rarest terms, without those that are too common to say anything.
    fn select(&self, connection: &Connection, terms: Vec<Term>) -> Result<Vec<Term>> {
        let mut count = connection
            .prepare_cached("SELECT count(*) FROM passages_fts WHERE passages_fts MATCH ?1")?;
        let mut counted = Vec::with_capacity(terms.len());
        for term in terms {
            let mut matches = 0;
            for variant in &term.variants {
                matches += count.query_row([variant], |row| row.get::<_, i64>(0))?;
            }
            if matches > 0 {
                counted.push((matches, term));
            }
        }
        // Stable, so terms that are equally rare stay in the order of the query.
        counted.sort_by_key(|(matches, _)| *matches);
        let limit = self.tuning.common_term_share * self.collection;
        let is_rare = |matches: i64| matches as f64 <= limit;
        if counted
            .first()
            .is_some_and(|(matches, _)| is_rare(*matches))
        {
            counted.retain(|(matches, _)| is_rare(*matches));
        }
        counted.truncate(self.tuning.max_query_terms);
        Ok(counted.into_iter().map(|(_, term)| term).collect())
    }

    /// How strongly each passage contains the term, between 0 and `k1 + 1`.
    fn frequencies(&self, connection: &Connection, term: &Term) -> Result<HashMap<i64, f64>> {
        let weights = &self.tuning.columns;
        let mut statement = connection.prepare_cached(
            "SELECT f.rowid, -bm25(passages_fts, ?2, ?3, ?4, ?5), d.sz \
             FROM passages_fts f JOIN passages_fts_docsize d ON d.id = f.rowid \
             WHERE passages_fts MATCH ?1",
        )?;
        let mut best: HashMap<i64, f64> = HashMap::new();
        for variant in &term.variants {
            let mut rows = statement.query(params![
                variant,
                weights.title,
                weights.heading,
                weights.body,
                weights.exact
            ])?;
            let mut matches = Vec::new();
            while let Some(row) = rows.next()? {
                let sizes = row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?;
                let length = index::token_count(sizes) as f64 / self.average_length;
                matches.push((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?, length));
            }
            let idf = self.fts5_idf(matches.len() as f64);
            for (passage, score, length) in matches {
                let frequency = self.frequency(score / idf, length);
                best.entry(passage)
                    .and_modify(|best| *best = best.max(frequency))
                    .or_insert(frequency);
            }
        }
        Ok(best)
    }

    /// Replaces the parameters of FTS5 in the part of a score that comes from the passage.
    fn frequency(&self, fts5: f64, length: f64) -> f64 {
        // fts5 = f * (k1 + 1) / (f + k1 * norm), solved for the weighted number of matches f. It never reaches k1 + 1,
        // but rounding can bring it there for a passage full of matches.
        let ratio = fts5 / (FTS5_K1 + 1.0 - fts5).max(1e-9);
        let matches = ratio * FTS5_K1 * (1.0 - FTS5_B + FTS5_B * length);
        let (k1, b) = (self.tuning.saturation, self.tuning.length_penalty);
        matches * (k1 + 1.0) / (matches + k1 * (1.0 - b + b * length))
    }

    fn idf(&self, matches: f64) -> f64 {
        ((self.collection - matches + 0.5) / (matches + 0.5)).ln_1p()
    }

    /// The factor `bm25()` applied to a term with this many matches.
    fn fts5_idf(&self, matches: f64) -> f64 {
        let idf = ((self.passages - matches + 0.5) / (matches + 0.5)).ln();
        if idf <= 0.0 { FTS5_MIN_IDF } else { idf }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoring(tuning: &Tuning) -> Scoring<'_> {
        Scoring {
            passages: 1000.0,
            average_length: 100.0,
            collection: 1000.0,
            tuning,
        }
    }

    fn bm25(matches: f64, length: f64, k1: f64, b: f64) -> f64 {
        matches * (k1 + 1.0) / (matches + k1 * (1.0 - b + b * length))
    }

    #[test]
    fn other_parameters_replace_those_of_fts5() {
        for (k1, b) in [(1.2, 0.75), (0.9, 0.4), (2.0, 0.0)] {
            let tuning = Tuning {
                saturation: k1,
                length_penalty: b,
                ..Tuning::default()
            };
            for (matches, length) in [(1.0, 1.0), (7.0, 0.1), (40.0, 5.0)] {
                let given = bm25(matches, length, FTS5_K1, FTS5_B);
                let expected = bm25(matches, length, k1, b);
                let found = scoring(&tuning).frequency(given, length);
                assert!((found - expected).abs() < 1e-9, "{found} {expected}");
            }
        }
    }

    #[test]
    fn a_rare_word_counts_more_than_a_common_one() {
        let tuning = Tuning::default();
        let scoring = scoring(&tuning);
        assert!(scoring.idf(1.0) > scoring.idf(10.0));
        assert!(scoring.idf(10.0) > scoring.idf(900.0));
        assert!(scoring.idf(1000.0) > 0.0);
    }
}
