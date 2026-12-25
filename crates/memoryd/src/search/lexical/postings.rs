//! Reads from the text index which passages have a term, and how often.
//!
//! FTS5 answers a query with `bm25()`, which looks up the length of every match. Most matches of a common word are never
//! looked at again, so the mentions of a word are read from the vocabulary of the index instead, and a length only where
//! it decides something.

use std::cmp::Reverse;

use rusqlite::{CachedStatement, Connection, Rows, params};

use crate::db::index::{Tokens, Totals};
use crate::db::vocabulary::VOCABULARY;
use crate::text::{Form, Term, Variant, WordRange};
use crate::{ColumnWeights, Result};

/// The parameters that are compiled into the `bm25()` of FTS5.
const FTS5_K1: f64 = 1.2;
const FTS5_B: f64 = 0.75;
/// The lowest inverse document frequency it uses.
const FTS5_MIN_IDF: f64 = 1e-6;

/// The mentions of all words from one to another.
const BETWEEN: &str =
    "SELECT doc, col, term FROM temp.passages_vocabulary WHERE term >= ?1 AND term <= ?2";

/// A passage that has a term.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mention {
    pub(super) passage: i64,
    /// How often, weighted by column.
    pub(super) times: f64,
    /// The best form in which it has it.
    pub(super) form: Form,
    /// The same without the name of its author. `None` when only that has it.
    pub(super) said: Option<Form>,
}

impl Mention {
    fn add(&mut self, other: &Self) {
        self.times += other.times;
        self.form = self.form.max(other.form);
        self.said = self.said.max(other.said);
    }
}

/// Every passage with a term, in the order of the passages.
pub(super) fn mentions(
    connection: &Connection,
    term: &Term,
    weights: &ColumnWeights,
    totals: &Totals,
) -> Result<Vec<Mention>> {
    let mut all = Vec::new();
    for variant in &term.variants {
        let mut found = match variant.range() {
            Some(range) => from_vocabulary(connection, variant, &range, weights)?,
            None => from_phrase(connection, variant, weights, totals)?,
        };
        all.append(&mut found);
    }
    if let Some(both) = term.splits.first() {
        // Both parts of a compound together are one longer word that is said once.
        let mut said = Said::of(connection, &both_expression(both))?;
        let once = |passage| Mention {
            passage,
            times: weights.body,
            form: Form::Part,
            said: said.has(passage).then_some(Form::Part),
        };
        all.extend(passages(connection, &both_expression(both))?.map(once));
    }
    if term.variants.len() + term.splits.len() > 1 {
        all.sort_by(|a, b| {
            let best = b.form.cmp(&a.form).then(b.times.total_cmp(&a.times));
            a.passage.cmp(&b.passage).then(best)
        });
        all.dedup_by(|later, best| {
            let is_same = later.passage == best.passage;
            if is_same {
                best.said = best.said.max(later.said);
            }
            is_same
        });
    }
    Ok(all)
}

/// The same without looking how often: every match counts like a single mention, which takes a fraction of the time.
pub(super) fn once_each(connection: &Connection, term: &Term) -> Result<Vec<Mention>> {
    let mut all: Vec<Mention> = Vec::new();
    let found_by = |expression: &str| -> Result<Vec<Mention>> {
        let mut said = Said::of(connection, expression)?;
        let once = |passage| Mention {
            passage,
            times: 1.0,
            form: Form::Same,
            said: said.has(passage).then_some(Form::Same),
        };
        Ok(passages(connection, expression)?.map(once).collect())
    };
    for both in &term.splits {
        all.extend(found_by(&both_expression(both))?);
    }
    for variant in &term.variants {
        match variant.range() {
            Some(range @ WordRange::Among(_)) => {
                let found =
                    from_vocabulary(connection, variant, &range, &ColumnWeights::default())?;
                all.extend(found.into_iter().map(|mention| Mention {
                    times: 1.0,
                    form: Form::Same,
                    said: Some(Form::Same),
                    ..mention
                }));
            }
            _ => all.extend(found_by(&variant.expression())?),
        }
    }
    all.sort_unstable_by_key(|mention| (mention.passage, Reverse(mention.said)));
    all.dedup_by_key(|mention| mention.passage);
    Ok(all)
}

/// Which passages have an expression in something else than the name of their author.
enum Said {
    /// No name of an author has it.
    All,
    /// These, in their order.
    Some(std::iter::Peekable<std::vec::IntoIter<i64>>),
}

impl Said {
    fn of(connection: &Connection, expression: &str) -> Result<Self> {
        let is_in_name = count_expression(connection, &format!("author : ({expression})"), 1)? > 0;
        if !is_in_name {
            return Ok(Self::All);
        }
        let said = passages(connection, &format!("- author : ({expression})"))?;
        Ok(Self::Some(said.peekable()))
    }

    /// Has to be asked in the order of the passages.
    fn has(&mut self, passage: i64) -> bool {
        match self {
            Self::All => true,
            Self::Some(said) => {
                while said.next_if(|earlier| *earlier < passage).is_some() {}
                said.peek() == Some(&passage)
            }
        }
    }
}

/// Number of passages with a term, but no more than `enough` for each variant.
pub(super) fn count(connection: &Connection, term: &Term, enough: i64) -> Result<i64> {
    let variants = term.variants.iter().map(|variant| match variant {
        Variant::Entries { passages, .. } => Ok(*passages),
        Variant::Words { .. } => count_expression(connection, &variant.expression(), enough),
    });
    let splits = term.splits.iter().map(both_expression);
    let splits = splits.map(|both| count_expression(connection, &both, enough));
    variants.chain(splits).sum()
}

/// Whether a passage has both parts of a compound.
pub(super) fn has_both(connection: &Connection, both: &[Variant; 2]) -> Result<bool> {
    Ok(count_expression(connection, &both_expression(both), 1)? > 0)
}

fn both_expression([first, second]: &[Variant; 2]) -> String {
    format!("{} AND {}", first.expression(), second.expression())
}

fn count_expression(connection: &Connection, expression: &str, enough: i64) -> Result<i64> {
    Ok(connection
        .prepare_cached(
            "SELECT count(*) FROM (SELECT 1 FROM passages_fts WHERE passages_fts MATCH ?1 LIMIT ?2)",
        )?
        .query_row(params![expression, enough], |row| row.get(0))?)
}

fn passages(connection: &Connection, expression: &str) -> Result<std::vec::IntoIter<i64>> {
    let passages: Vec<i64> = connection
        .prepare_cached(
            "SELECT rowid FROM passages_fts WHERE passages_fts MATCH ?1 ORDER BY rowid",
        )?
        .query_map([expression], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(passages.into_iter())
}

fn from_vocabulary(
    connection: &Connection,
    variant: &Variant,
    range: &WordRange,
    weights: &ColumnWeights,
) -> Result<Vec<Mention>> {
    let mut found: Vec<Mention> = Vec::new();
    // Rows come in the order of their words, like `among`, which has those that count, or is empty when all do.
    let mut add = |mut rows: Rows<'_>, among: &[String]| -> Result<()> {
        let mut among = among.iter().peekable();
        let counts_all = among.peek().is_none();
        while let Some(row) = rows.next()? {
            let word = row.get_ref(2)?.as_str().map_err(rusqlite::Error::from)?;
            while among.next_if(|wanted| wanted.as_str() < word).is_some() {}
            if !counts_all && among.peek().is_none_or(|wanted| *wanted != word) {
                continue;
            }
            let passage = row.get(0)?;
            let column = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            let form = variant.form(word);
            let mention = Mention {
                passage,
                times: weight_of(weights, column),
                form,
                said: (column != "author").then_some(form),
            };
            match found.last_mut() {
                Some(last) if last.passage == passage => last.add(&mention),
                _ => found.push(mention),
            }
        }
        Ok(())
    };
    let is_one = match range {
        WordRange::Each(words) => {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT doc, col, term FROM temp.{VOCABULARY} WHERE term = ?1"
            ))?;
            for word in *words {
                add(statement.query([word])?, &[])?;
            }
            words.len() == 1
        }
        WordRange::Among(words) => {
            let (Some(first), Some(last)) = (words.first(), words.last()) else {
                return Ok(found);
            };
            let mut statement = connection.prepare_cached(BETWEEN)?;
            add(statement.query([first, last])?, words)?;
            false
        }
        WordRange::From { first, last } => {
            let mut statement = connection.prepare_cached(BETWEEN)?;
            add(statement.query([first, last.as_str()])?, &[])?;
            false
        }
    };
    if !is_one {
        // One word after the other, each in the order of the passages.
        found.sort_by_key(|mention| mention.passage);
        found.dedup_by(|later, first| {
            let is_same = later.passage == first.passage;
            if is_same {
                first.add(later);
            }
            is_same
        });
    }
    Ok(found)
}

fn weight_of(weights: &ColumnWeights, column: &str) -> f64 {
    match column {
        "title" => weights.title,
        "heading" => weights.heading,
        "exact" => weights.exact,
        "author" => weights.author,
        "hints" => weights.hints,
        _ => weights.body,
    }
}

/// For what is not one word of the vocabulary. The number of matches is worked out from the score.
fn from_phrase(
    connection: &Connection,
    variant: &Variant,
    weights: &ColumnWeights,
    totals: &Totals,
) -> Result<Vec<Mention>> {
    let mut statement = connection.prepare_cached(
        "SELECT f.rowid, -bm25(passages_fts, ?2, ?3, ?4, ?5, ?6, ?7, ?4), d.sz \
         FROM passages_fts f CROSS JOIN passages_fts_docsize d ON d.id = f.rowid \
         WHERE passages_fts MATCH ?1 ORDER BY f.rowid",
    )?;
    let mut rows = statement.query(params![
        variant.expression(),
        weights.title,
        weights.heading,
        weights.body,
        weights.exact,
        weights.author,
        weights.hints
    ])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let sizes = row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?;
        let score: f64 = row.get(1)?;
        found.push((row.get(0)?, score, Tokens::of_passage(sizes).all));
    }
    let stored = totals.passages as f64;
    let average = totals.tokens.all as f64 / stored.max(1.0);
    let idf = fts5_idf(found.len() as f64, stored);
    let mut exact = if variant.finds_longer() {
        passages(connection, &variant.whole_expression())?
    } else {
        Vec::new().into_iter()
    }
    .peekable();
    let mut said = Said::of(connection, &variant.expression())?;
    let mention = |(passage, score, tokens)| {
        while exact.next_if(|earlier| *earlier < passage).is_some() {}
        let is_longer = variant.finds_longer() && exact.peek() != Some(&passage);
        let form = if is_longer { Form::Longer } else { Form::Same };
        Mention {
            passage,
            times: times(score / idf, tokens as f64 / average),
            form,
            said: said.has(passage).then_some(form),
        }
    };
    Ok(found.into_iter().map(mention).collect())
}

/// The factor `bm25()` applied to a phrase with this many matches.
fn fts5_idf(matches: f64, passages: f64) -> f64 {
    let idf = ((passages - matches + 0.5) / (matches + 0.5)).ln();
    if idf <= 0.0 { FTS5_MIN_IDF } else { idf }
}

/// The weighted number of matches behind a score of FTS5 without its inverse document frequency.
fn times(fts5: f64, length: f64) -> f64 {
    // fts5 = f * (k1 + 1) / (f + k1 * norm), solved for f. It never reaches k1 + 1, but rounding can bring it there for a
    // passage full of matches.
    let ratio = fts5 / (FTS5_K1 + 1.0 - fts5).max(1e-9);
    ratio * FTS5_K1 * (1.0 - FTS5_B + FTS5_B * length)
}

/// Looks up what a passage is, for those that a search looks at one by one.
pub(super) struct Passages<'a> {
    sizes: CachedStatement<'a>,
    sources: CachedStatement<'a>,
}

impl<'a> Passages<'a> {
    pub(super) fn new(connection: &'a Connection) -> Result<Self> {
        Ok(Self {
            sizes: connection
                .prepare_cached("SELECT sz FROM passages_fts_docsize WHERE id = ?1")?,
            sources: connection.prepare_cached("SELECT source_id FROM passages WHERE id = ?1")?,
        })
    }

    /// The number of its words.
    pub(super) fn words(&mut self, passage: i64) -> Result<u64> {
        Ok(self.sizes.query_row([passage], |row| {
            Ok(Tokens::of_passage(row.get_ref(0)?.as_blob()?).text)
        })?)
    }

    pub(super) fn source(&mut self, passage: i64) -> Result<i64> {
        Ok(self.sources.query_row([passage], |row| row.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::index;
    use crate::text::Tongue;
    use crate::text::{Matching, query_terms};
    use crate::{Document, Language, Options, Store};

    /// The two ways to read a word agree, so that it does not matter which one is taken.
    #[test]
    fn the_vocabulary_says_what_the_scores_say() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(directory.path().join("memory.db"), Options::default()).unwrap();
        for (id, text) in [
            ("a", "# Retries\n\nWe retry a payment and retry it again."),
            (
                "b",
                "The retrieval of the payments takes long, longer than the retries.",
            ),
            ("c", "Nothing of this."),
        ] {
            let document = Document::new(id, text).title("Payments");
            store.put_document(&document).unwrap();
        }
        let weights = ColumnWeights::default();
        let matching = Matching {
            min_prefix_chars: Some(5),
            min_part_chars: None,
        };
        let terms = query_terms(
            "retries payment nothing",
            std::iter::once(Tongue::In(Language::English)).collect(),
            matching,
        );
        assert_eq!(terms.len(), 3);
        let compared = store.database.read(|connection| {
            let totals = index::totals(connection)?;
            for variant in terms.iter().flat_map(|term| &term.variants) {
                let range = variant.range().unwrap();
                let words = from_vocabulary(connection, variant, &range, &weights)?;
                let scores = from_phrase(connection, variant, &weights, &totals)?;
                assert!(!words.is_empty());
                assert_eq!(words.len(), scores.len());
                for (word, score) in words.iter().zip(&scores) {
                    assert_eq!((word.passage, word.form), (score.passage, score.form));
                    assert!(
                        (word.times - score.times).abs() < 1e-3,
                        "{word:?} {score:?}"
                    );
                }
            }
            Ok(())
        });
        compared.unwrap();
    }

    #[test]
    fn the_number_of_matches_is_worked_out_from_a_score() {
        for (matches, length) in [(1.0, 1.0), (7.0, 0.1), (40.0, 5.0)] {
            let score =
                matches * (FTS5_K1 + 1.0) / (matches + FTS5_K1 * (1.0 - FTS5_B + FTS5_B * length));
            assert!((times(score, length) - matches).abs() < 1e-9);
        }
    }
}
