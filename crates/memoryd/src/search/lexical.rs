//! The lexical channel: BM25 for the order, and evidence that means the same in every store for the gate.
//!
//! # Order
//!
//! FTS5 computes BM25, but with fixed parameters and with an inverse document frequency that drops to nothing for a
//! word that occurs in half of the passages. So every term is searched on its own, the weighted number of its matches is
//! worked out from the score FTS5 gives, and the formula is evaluated here:
//!
//! ```text
//! score(passage) = sum over terms: idf(df) * frequency(term, passage)
//! idf(df)        = ln(1 + (N - df + 0.5) / (df + 0.5)),  N = max(passages, 100)
//! frequency      = f * (k1 + 1) / (f + k1 * (1 - b + b * length / average length))
//! ```
//!
//! `f` counts the matches weighted by column and `k1` is [`Tuning::saturation`]. `b` follows from
//! [`Tuning::length_prior`] words that are added to every length, because the length of a message of five words says
//! nothing and that of a page does:
//!
//! ```text
//! b = length_penalty * average length / (average length + length_prior)
//! ```
//!
//! The best passages are then scored again as what they are part of, see [`Matches::refine`].
//!
//! # Evidence
//!
//! The score says which passage is better, not whether it is good. It depends on how long the passage is compared
//! with the others in the store, and on the store's size. Evidence therefore leaves out how often and in how long a
//! text a term occurs, and compares what the passage contains with what the query asks for:
//!
//! ```text
//! evidence(passage) = sum over the terms it contains: idf / sum over the heaviest terms of the query: idf
//! ```
//!
//! Here `N` is at least [`Tuning::min_collection`]. In a new store a word that is in most memories would otherwise weigh next
//! to nothing against one that occurs nowhere. The order does not have that problem, and there the words that tell the
//! passages apart have to stand out.
//!
//! A term of the query that occurs nowhere counts below the line, as heavy as one that occurs once: a question that is
//! mostly about things the store has never heard of is not answered by the one word it knows.

use std::cmp::Reverse;
use std::rc::Rc;

use rusqlite::{Connection, params};

use super::candidates::{Candidate, Scored};
use crate::db::index::{self, Tokens};
use crate::sources::Scope;
use crate::text::{Exact, Matching, Term, Variant, index_words, query_terms};
use crate::{Language, Result, SourceKind, Tuning};

/// The parameters that are compiled into the `bm25()` of FTS5.
const FTS5_K1: f64 = 1.2;
const FTS5_B: f64 = 0.75;
/// The lowest inverse document frequency it uses.
const FTS5_MIN_IDF: f64 = 1e-6;

/// A store with fewer passages is ranked as if it had this many, so that a word in two of three passages has some weight.
const FEWEST_PASSAGES: f64 = 100.0;

/// A set of terms of the query, one bit for each. A query has fewer terms than this has bits.
type TermSet = u64;

/// A passage that contains a term of the query.
struct Match {
    passage: i64,
    source: i64,
    score: f64,
    /// Terms found as they are, and terms of which only a longer word was found.
    exact: TermSet,
    longer: TermSet,
}

/// How much of the query a passage contains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Evidence {
    /// From 0 to 1.
    pub(super) share: f64,
    pub(super) terms: u32,
}

/// Every passage inside the scope that contains a term of the query, by passage.
#[derive(Default)]
pub(super) struct Matches {
    list: Vec<Match>,
    terms: Vec<Term>,
    /// Inverse document frequency of each term, for the order.
    weights: Vec<f64>,
    /// The same for the evidence.
    telling: Vec<f64>,
    /// The matches of each term, by passage.
    found: Vec<Vec<Frequency>>,
    /// Terms that only order: they are too common to say that a passage is about the query.
    common: TermSet,
    /// Weight that makes an evidence of 1.
    asked: f64,
    /// What a longer word counts.
    longer_weight: f64,
}

impl Matches {
    /// Finds nothing when no passage can reach an evidence of `needed`, because then the words of the query say nothing.
    pub(super) fn find(
        connection: &Connection,
        text: &str,
        languages: &[Language],
        scope: &Scope,
        needed: f64,
        tuning: &Tuning,
    ) -> Result<Self> {
        let scoring = Scoring::new(connection, languages, tuning)?;
        let terms = query_terms(
            text,
            languages,
            Matching {
                min_prefix_chars: tuning.min_prefix_chars,
                min_part_chars: tuning.min_part_chars,
            },
        );
        let selected = scoring.select(connection, terms)?;
        if scoring.best_evidence(&selected) < needed {
            return Ok(Self::default());
        }
        let mut matches = Self {
            longer_weight: scoring.longer_weight,
            ..Self::default()
        };
        for (index, (_, term)) in selected.terms.into_iter().enumerate() {
            let found = scoring.frequencies(connection, &term, index < selected.scored)?;
            let count = found.len() as f64;
            let weight = idf(count, scoring.passages.max(FEWEST_PASSAGES));
            matches.add(&found, weight, scope);
            matches.terms.push(term);
            matches.weights.push(weight);
            matches.telling.push(scoring.idf(count));
            matches.found.push(found);
            if index >= selected.telling {
                matches.common |= 1 << index;
            }
        }
        matches.asked = scoring.asked(&matches.telling[..selected.telling], selected.unknown);
        Ok(matches)
    }

    /// Merges the matches of the next term, which are in the order of the passages like the list.
    fn add(&mut self, found: &[Frequency], weight: f64, scope: &Scope) {
        let term: TermSet = 1 << self.terms.len();
        let mut merged = Vec::with_capacity(self.list.len() + found.len());
        let mut known = std::mem::take(&mut self.list).into_iter().peekable();
        for found in found {
            while let Some(earlier) = known.next_if(|earlier| earlier.passage < found.passage) {
                merged.push(earlier);
            }
            let mut entry = match (
                known.next_if(|earlier| earlier.passage == found.passage),
                found.source,
            ) {
                (Some(earlier), _) => earlier,
                (None, Some(source)) if scope.allows(source, found.passage) => Match {
                    passage: found.passage,
                    source,
                    score: 0.0,
                    exact: 0,
                    longer: 0,
                },
                _ => continue,
            };
            entry.score += weight * found.frequency;
            if found.exact {
                entry.exact |= term;
            } else {
                entry.longer |= term;
            }
            merged.push(entry);
        }
        merged.extend(known);
        self.list = merged;
    }

    pub(super) fn scored(&self) -> Vec<Scored> {
        self.list
            .iter()
            .map(|found| Scored {
                passage: found.passage,
                source: found.source,
                score: found.score,
            })
            .collect()
    }

    /// Scores the best passages again as parts of what they belong to, and brings them into the new order. A long turn is one
    /// text in several pieces: its score is that of the whole turn, with the words of all pieces and their length, and its
    /// pieces keep their order. The best piece alone would favour the turns with many.
    pub(super) fn refine(
        &self,
        connection: &Connection,
        best: &mut [(Rc<Candidate>, Scored)],
        languages: &[Language],
        tuning: &Tuning,
    ) -> Result<()> {
        let scoring = Scoring::new(connection, languages, tuning)?;
        for (candidate, scored) in &mut *best {
            if candidate.kind != SourceKind::Conversation {
                continue;
            }
            let pieces = pieces(connection, scored.source, candidate.n)?;
            if pieces.len() > 1 {
                let top = pieces.iter().map(|piece| self.score(piece.passage));
                let top = top.fold(scored.score, f64::max);
                scored.score *= self.score_together(&pieces, &scoring) / top;
            }
        }
        best.sort_by_key(|(_, scored)| Reverse(*scored));
        Ok(())
    }

    fn score_together(&self, pieces: &[Piece], scoring: &Scoring<'_>) -> f64 {
        let tokens: u64 = pieces.iter().map(|piece| piece.tokens).sum();
        let length = tokens as f64 / scoring.average_length;
        let terms = self.found.iter().zip(&self.weights);
        terms
            .map(|(found, weight)| {
                let mentions = pieces.iter().filter_map(|piece| {
                    let at = found.binary_search_by_key(&piece.passage, |found| found.passage);
                    Some(found.get(at.ok()?)?.mentions)
                });
                weight * scoring.saturated(mentions.sum(), length)
            })
            .sum()
    }

    fn get(&self, passage: i64) -> Option<&Match> {
        let index = self
            .list
            .binary_search_by_key(&passage, |found| found.passage)
            .ok()?;
        self.list.get(index)
    }

    /// Zero for a passage without a term of the query.
    pub(super) fn score(&self, passage: i64) -> f64 {
        self.get(passage).map_or(0.0, |found| found.score)
    }

    /// Terms that name the author of a turn are left out: that somebody wrote something is no evidence that it is about
    /// what was asked. `None` when nothing else is found.
    pub(super) fn evidence(
        &self,
        passage: i64,
        author: Option<&str>,
        languages: &[Language],
    ) -> Option<Evidence> {
        let found = self.get(passage)?;
        let names = author.map_or(0, |author| self.terms_in(&index_words(author, languages)));
        let telling = !(names | self.common);
        let (exact, longer) = (found.exact & telling, found.longer & telling);
        let terms = (exact | longer).count_ones();
        if terms == 0 {
            return None;
        }
        let weight = self.weight(exact) + self.longer_weight * self.weight(longer);
        Some(Evidence {
            share: (weight / self.asked).min(1.0),
            terms,
        })
    }

    fn weight(&self, terms: TermSet) -> f64 {
        let weights = self.telling.iter().enumerate();
        weights
            .filter(|(index, _)| terms & (1 << index) != 0)
            .map(|(_, weight)| weight)
            .sum()
    }

    fn terms_in(&self, words: &str) -> TermSet {
        let mut found = 0;
        for (index, term) in self.terms.iter().enumerate() {
            let is_named = |word| term.variants.iter().any(|variant| variant.finds(word));
            if words.split(' ').any(is_named) {
                found |= 1 << index;
            }
        }
        found
    }
}

struct Scoring<'a> {
    passages: f64,
    /// Words of the average passage as FTS5 counts them, which includes the hints.
    fts5_length: f64,
    /// The same without the hints. They are no part of the text, so many of them do not make it a long one.
    average_length: f64,
    /// Size of the store for the evidence.
    collection: f64,
    /// What a match counts that is not the word itself but one it starts or ends.
    longer_weight: f64,
    tuning: &'a Tuning,
}

struct Selected {
    /// With the sum of the matches of their variants, from the rarest on.
    terms: Vec<(i64, Term)>,
    /// How many of them, from the first on, count as evidence.
    telling: usize,
    /// How many of them, from the first on, are scored in full.
    scored: usize,
    /// Number of terms that occur nowhere in the store.
    unknown: usize,
}

/// How strongly a passage contains a term.
struct Frequency {
    passage: i64,
    /// `None` when the term only counts for passages that have a rarer one.
    source: Option<i64>,
    /// Weighted by column, before saturation and length.
    mentions: f64,
    /// Between 0 and `k1 + 1`.
    frequency: f64,
    /// Whether it has the term itself and not only a longer word.
    exact: bool,
}

impl<'a> Scoring<'a> {
    fn new(connection: &Connection, languages: &[Language], tuning: &'a Tuning) -> Result<Self> {
        let totals = index::totals(connection)?;
        let average = |tokens: u64| tokens as f64 / totals.passages.max(1) as f64;
        Ok(Self {
            passages: totals.passages as f64,
            fts5_length: average(totals.tokens.all),
            // A store can have passages with nothing but hints.
            average_length: average(totals.tokens.text).max(1.0),
            collection: totals.passages.max(tuning.min_collection) as f64,
            longer_weight: if languages.iter().any(|language| language.joins_words()) {
                tuning.part_weight
            } else {
                tuning.prefix_weight
            },
            tuning,
        })
    }

    /// Number of matches from which on a term is common. In a store of a few passages a word that occurs in two of them
    /// is not.
    fn common(&self) -> f64 {
        let passages = self.passages.max(FEWEST_PASSAGES);
        (self.tuning.common_term_share * passages).clamp(0.0, passages)
    }

    /// The rarest terms. While a rarer one remains, a common one is dropped, or only helps with the order if it has so few
    /// matches that reading them costs next to nothing.
    fn select(&self, connection: &Connection, terms: Vec<Term>) -> Result<Selected> {
        let common = self.common();
        let cheap = i64::try_from(self.tuning.common_matches).unwrap_or(i64::MAX);
        // Counting a common term to the end would cost more than searching the rare ones.
        let enough = (common as i64).max(cheap).saturating_add(1);
        let mut unknown = 0;
        let mut counted = Vec::with_capacity(terms.len());
        for mut term in terms {
            keep_one_split(connection, &mut term)?;
            match count(connection, &term, enough)? {
                0 => unknown += 1,
                matches => counted.push((matches, term)),
            }
        }
        let is_rare = |matches: i64| matches as f64 <= common;
        let has_rare = counted.iter().any(|(matches, _)| is_rare(*matches));
        if has_rare {
            counted.retain(|(matches, _)| is_rare(*matches) || *matches <= cheap);
        } else {
            counted.truncate(self.tuning.max_query_terms);
            for (matches, term) in &mut counted {
                *matches = count(connection, term, i64::MAX)?;
            }
        }
        // Stable, so terms that are equally rare stay in the order of the query.
        counted.sort_by_key(|(matches, _)| *matches);
        counted.truncate(self.tuning.max_query_terms);

        let budget = i64::try_from(self.tuning.max_matches).unwrap_or(i64::MAX);
        let mut spent: i64 = 0;
        let affordable = counted.iter().take_while(|(matches, _)| {
            spent = spent.saturating_add(*matches);
            spent <= budget
        });
        let scored = affordable.count().max(1);
        let rare = counted.iter().filter(|(matches, _)| is_rare(*matches));
        Ok(Selected {
            telling: if has_rare {
                rare.count()
            } else {
                counted.len()
            },
            scored,
            terms: counted,
            unknown,
        })
    }

    /// The evidence of a passage with every term, or a little more: variants can share matches, and a term has at least
    /// as many as the average of its variants.
    fn best_evidence(&self, selected: &Selected) -> f64 {
        let weights: Vec<f64> = selected.terms[..selected.telling]
            .iter()
            .map(|(matches, term)| self.idf(*matches as f64 / term.variants.len() as f64))
            .collect();
        weights.iter().sum::<f64>() / self.asked(&weights, selected.unknown)
    }

    /// The weight a passage has to match for an evidence of 1.
    fn asked(&self, weights: &[f64], unknown: usize) -> f64 {
        let mut weights: Vec<f64> = weights.to_vec();
        weights.extend(std::iter::repeat_n(self.idf(1.0), unknown));
        weights.sort_by(|a, b| b.total_cmp(a));
        let asked: f64 = weights.iter().take(self.tuning.evidence_terms.max(1)).sum();
        // A query with nothing but words that are everywhere asks for less than one that says something. With this
        // floor such words give the evidence they are worth, down to none for a word in every passage.
        asked.max(self.idf(self.common()))
    }

    /// The matches of a term in the order of the passages. Without `scored` every match counts like a single mention,
    /// which takes a fraction of the time.
    fn frequencies(
        &self,
        connection: &Connection,
        term: &Term,
        scored: bool,
    ) -> Result<Vec<Frequency>> {
        let mut all = Vec::new();
        if let Some(both) = term.splits.first() {
            all = self.matches_of_both(connection, &both_expression(both))?;
        }
        for variant in &term.variants {
            let expression = variant.expression();
            let mut found = if scored {
                self.matches_of(connection, &expression)?
            } else {
                let mention = |passage| Frequency {
                    passage,
                    source: None,
                    mentions: 1.0,
                    frequency: 1.0,
                    exact: true,
                };
                let passages = passages_with(connection, &expression)?;
                passages.into_iter().map(mention).collect()
            };
            match variant.exact() {
                Exact::All => {}
                Exact::Of(expression) => {
                    self.discount_longer_words(connection, &expression, &mut found)?;
                }
                Exact::None => found.iter_mut().for_each(|found| self.discount(found)),
            }
            all.append(&mut found);
        }
        if term.variants.len() + term.splits.len() > 1 {
            all.sort_by_key(|found| (found.passage, Reverse(found.exact)));
            all.dedup_by(|later, best| {
                let is_same = later.passage == best.passage;
                if is_same {
                    best.frequency = best.frequency.max(later.frequency);
                    best.mentions = best.mentions.max(later.mentions);
                }
                is_same
            });
        }
        Ok(all)
    }

    fn matches_of(&self, connection: &Connection, expression: &str) -> Result<Vec<Frequency>> {
        let weights = &self.tuning.columns;
        // The order of the joins is fixed because only the text index can start the search.
        let mut statement = connection.prepare_cached(
            "SELECT f.rowid, p.source_id, -bm25(passages_fts, ?2, ?3, ?4, ?5, ?6, ?7), d.sz \
             FROM passages_fts f CROSS JOIN passages_fts_docsize d ON d.id = f.rowid \
             CROSS JOIN passages p ON p.id = f.rowid \
             WHERE passages_fts MATCH ?1 ORDER BY f.rowid",
        )?;
        let mut rows = statement.query(params![
            expression,
            weights.title,
            weights.heading,
            weights.body,
            weights.exact,
            weights.author,
            weights.hints
        ])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let sizes = row.get_ref(3)?.as_blob().map_err(rusqlite::Error::from)?;
            let score: f64 = row.get(2)?;
            found.push((row.get(0)?, row.get(1)?, score, Tokens::of_passage(sizes)));
        }
        let idf = self.fts5_idf(found.len() as f64);
        Ok(found
            .into_iter()
            .map(|(passage, source, score, tokens)| {
                let mentions = mentions(score / idf, tokens.all as f64 / self.fts5_length);
                let length = tokens.text as f64 / self.average_length;
                Frequency {
                    passage,
                    source,
                    mentions,
                    frequency: self.saturated(mentions, length),
                    exact: true,
                }
            })
            .collect())
    }

    /// Passages that have both parts of a compound of the query, which counts like a longer word that is said once.
    fn matches_of_both(&self, connection: &Connection, expression: &str) -> Result<Vec<Frequency>> {
        let mut statement = connection.prepare_cached(
            "SELECT f.rowid, p.source_id, d.sz \
             FROM passages_fts f CROSS JOIN passages_fts_docsize d ON d.id = f.rowid \
             CROSS JOIN passages p ON p.id = f.rowid \
             WHERE passages_fts MATCH ?1 ORDER BY f.rowid",
        )?;
        let mut rows = statement.query([expression])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let sizes = row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?;
            let length = Tokens::of_passage(sizes).text as f64 / self.average_length;
            let mut frequency = Frequency {
                passage: row.get(0)?,
                source: row.get(1)?,
                mentions: 1.0,
                frequency: self.saturated(1.0, length),
                exact: true,
            };
            self.discount(&mut frequency);
            found.push(frequency);
        }
        Ok(found)
    }

    /// Lowers a match that is not the word itself.
    fn discount(&self, found: &mut Frequency) {
        found.exact = false;
        found.frequency *= self.longer_weight;
        found.mentions *= self.longer_weight;
    }

    /// Lowers the matches that `expression`, the stem on its own, does not have.
    fn discount_longer_words(
        &self,
        connection: &Connection,
        expression: &str,
        found: &mut [Frequency],
    ) -> Result<()> {
        // Usually every match is the stem itself, and counting is much faster than reading.
        if count_expression(connection, expression, i64::MAX)? == found.len() as i64 {
            return Ok(());
        }
        let mut exact = passages_with(connection, expression)?
            .into_iter()
            .peekable();
        for found in found {
            while exact.next_if(|passage| *passage < found.passage).is_some() {}
            if exact.peek() != Some(&found.passage) {
                self.discount(found);
            }
        }
        Ok(())
    }

    /// The part of the score that comes from the passage: how much this many mentions count in a text of this length,
    /// which is relative to the average.
    fn saturated(&self, mentions: f64, length: f64) -> f64 {
        let k1 = self.tuning.saturation;
        let average = self.average_length;
        let b = self.tuning.length_penalty * average / (average + self.tuning.length_prior);
        if mentions == 0.0 {
            return 0.0;
        }
        mentions * (k1 + 1.0) / (mentions + k1 * (1.0 - b + b * length))
    }

    /// The weight of a term as evidence.
    fn idf(&self, matches: f64) -> f64 {
        idf(matches, self.collection)
    }

    /// The factor `bm25()` applied to a term with this many matches.
    fn fts5_idf(&self, matches: f64) -> f64 {
        let idf = ((self.passages - matches + 0.5) / (matches + 0.5)).ln();
        if idf <= 0.0 { FTS5_MIN_IDF } else { idf }
    }
}

fn idf(matches: f64, collection: f64) -> f64 {
    ((collection - matches + 0.5) / (matches + 0.5)).ln_1p()
}

/// The weighted number of matches behind a score of FTS5 without its inverse document frequency.
fn mentions(fts5: f64, length: f64) -> f64 {
    // fts5 = f * (k1 + 1) / (f + k1 * norm), solved for f. It never reaches k1 + 1, but rounding can bring it there for a
    // passage full of matches.
    let ratio = fts5 / (FTS5_K1 + 1.0 - fts5).max(1e-9);
    ratio * FTS5_K1 * (1.0 - FTS5_B + FTS5_B * length)
}

/// A piece of a turn, with the number of its words.
struct Piece {
    passage: i64,
    tokens: u64,
}

fn pieces(connection: &Connection, source: i64, n: u32) -> Result<Vec<Piece>> {
    let mut statement = connection.prepare_cached(
        "SELECT p.id, d.sz FROM passages p JOIN passages_fts_docsize d ON d.id = p.id \
         WHERE p.source_id = ?1 AND p.n = ?2 ORDER BY p.part",
    )?;
    let mut rows = statement.query(params![source, n])?;
    let mut pieces = Vec::new();
    while let Some(row) = rows.next()? {
        let sizes = row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?;
        pieces.push(Piece {
            passage: row.get(0)?,
            tokens: Tokens::of_passage(sizes).text,
        });
    }
    Ok(pieces)
}

/// How many words a passage has.
pub(super) fn words(connection: &Connection, passage: i64) -> Result<u64> {
    let mut statement =
        connection.prepare_cached("SELECT sz FROM passages_fts_docsize WHERE id = ?1")?;
    Ok(statement.query_row([passage], |row| {
        Ok(Tokens::of_passage(row.get_ref(0)?.as_blob()?).text)
    })?)
}

fn passages_with(connection: &Connection, expression: &str) -> Result<Vec<i64>> {
    let passages = connection
        .prepare_cached(
            "SELECT rowid FROM passages_fts WHERE passages_fts MATCH ?1 ORDER BY rowid",
        )?
        .query_map([expression], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(passages)
}

/// Number of passages with a term, but no more than `enough` for each variant.
fn count(connection: &Connection, term: &Term, enough: i64) -> Result<i64> {
    let variants = term.variants.iter().map(Variant::expression);
    variants
        .chain(term.splits.iter().map(both_expression))
        .map(|expression| count_expression(connection, &expression, enough))
        .sum()
}

fn both_expression([first, second]: &[Variant; 2]) -> String {
    format!("{} AND {}", first.expression(), second.expression())
}

/// Takes a compound of the query apart where the store has a passage with both sides, and nowhere else.
fn keep_one_split(connection: &Connection, term: &mut Term) -> Result<()> {
    let mut kept = None;
    for split in std::mem::take(&mut term.splits) {
        if count_expression(connection, &both_expression(&split), 1)? > 0 {
            kept = Some(split);
            break;
        }
    }
    term.splits.extend(kept);
    Ok(())
}

fn count_expression(connection: &Connection, expression: &str, enough: i64) -> Result<i64> {
    Ok(connection
        .prepare_cached(
            "SELECT count(*) FROM (SELECT 1 FROM passages_fts WHERE passages_fts MATCH ?1 LIMIT ?2)",
        )?
        .query_row(params![expression, enough], |row| row.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoring(tuning: &Tuning, passages: f64) -> Scoring<'_> {
        Scoring {
            passages,
            fts5_length: 100.0,
            average_length: 100.0,
            collection: passages,
            longer_weight: tuning.prefix_weight,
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
                length_prior: 0.0,
                ..Tuning::default()
            };
            for (matches, length) in [(1.0, 1.0), (7.0, 0.1), (40.0, 5.0)] {
                let given = bm25(matches, length, FTS5_K1, FTS5_B);
                let expected = bm25(matches, length, k1, b);
                let found = scoring(&tuning, 1000.0).saturated(mentions(given, length), length);
                assert!((found - expected).abs() < 1e-9, "{found} {expected}");
            }
        }
    }

    #[test]
    fn a_rare_word_counts_more_than_a_common_one() {
        let tuning = Tuning::default();
        let scoring = scoring(&tuning, 1000.0);
        assert!(scoring.idf(1.0) > scoring.idf(10.0));
        assert!(scoring.idf(10.0) > scoring.idf(900.0));
        assert!(scoring.idf(1000.0) > 0.0);
    }

    #[test]
    fn one_term_is_asked_for_in_full_up_to_the_common_ones() {
        let tuning = Tuning::default();
        for passages in [1000.0, 10_000.0, 1_000_000.0] {
            let scoring = scoring(&tuning, passages);
            for share in [0.0001, 0.01, 0.25] {
                let weight = scoring.idf((share * passages).max(1.0));
                assert_eq!(weight / scoring.asked(&[weight], 0), 1.0);
            }
            let everywhere = scoring.idf(passages);
            assert!(everywhere / scoring.asked(&[everywhere], 0) < 0.01);
        }
    }
}
