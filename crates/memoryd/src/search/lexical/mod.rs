//! The lexical channel: BM25 for the order, and evidence that means the same in every store for the gate.
//!
//! # Order
//!
//! FTS5 computes BM25, but with fixed parameters and with an inverse document frequency that drops to nothing for a
//! word that occurs in half of the passages. So every term is searched on its own, the [mentions](postings) in each
//! passage are read from the index, and the formula is evaluated here:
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
//! The length of a passage has to be looked up. A passage can score at most what it would without any length, so only
//! those are looked up whose bound reaches the best scores, see [`Matches::best`].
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

mod compounds;
mod postings;
mod selection;

use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::rc::Rc;

use rusqlite::{Connection, params};

use super::candidates::{Candidate, Scored};
use crate::db::index::Tokens;
use crate::sources::Scope;
use crate::text::{Form, Matching, Term, index_words, query_terms};
use crate::{Language, Result, Tuning};

use postings::{Mention, Passages};
use selection::{Scoring, idf};

/// A set of terms of the query, one bit for each. A query has fewer terms than this has bits.
type TermSet = u64;

/// Where to look for the words of a query.
#[derive(Clone, Copy)]
pub(super) struct Shelf<'a> {
    pub(super) connection: &'a Connection,
    pub(super) scope: &'a Scope,
}

/// A passage that contains a term of the query.
#[derive(Clone, Copy)]
struct Match {
    passage: i64,
    /// Its score if it had no length, which is more than it can have.
    bound: f64,
    /// The terms it has in each [`Form`].
    terms: [TermSet; 3],
}

impl Match {
    fn all(&self) -> TermSet {
        self.terms.iter().fold(0, |all, terms| all | terms)
    }
}

/// How much of the query a passage contains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Evidence {
    /// From 0 to 1.
    pub(super) share: f64,
    pub(super) terms: u32,
}

/// The passages with a term of the query.
struct Posting {
    /// Any of the words that find it.
    term: Term,
    mentions: Vec<Mention>,
    /// Whether it matters how often a passage has the term.
    is_counted: bool,
}

/// Every passage inside the scope that contains a term of the query, by passage.
pub(super) struct Matches<'a> {
    list: Vec<Match>,
    postings: Vec<Posting>,
    /// Inverse document frequency of each term, for the order.
    weights: Vec<f64>,
    /// The same for the evidence.
    telling: Vec<f64>,
    /// Terms that only order: they are too common to say that a passage is about the query.
    common: TermSet,
    /// Weight that makes an evidence of 1.
    asked: f64,
    scoring: Scoring<'a>,
}

impl<'a> Matches<'a> {
    /// The matches of every shelf. How rare a term is and how long a passage is on average are worked out over all of
    /// them together, as if they were one store.
    ///
    /// Finds nothing when no passage can reach an evidence of `needed`, because then the words of the query say nothing.
    pub(super) fn find(
        shelves: &[Shelf<'_>],
        text: &str,
        languages: &[Language],
        needed: f64,
        tuning: &'a Tuning,
    ) -> Result<Vec<Self>> {
        let scoring = Scoring::new(shelves, tuning)?;
        let matching = Matching {
            min_prefix_chars: tuning.min_prefix_chars,
            min_part_chars: tuning.min_part_chars,
        };
        let selected =
            scoring.select(shelves, query_terms(text, languages, matching), languages)?;
        let mut all: Vec<Self> = shelves.iter().map(|_| Self::nothing(&scoring)).collect();
        if scoring.best_evidence(&selected) < needed {
            return Ok(all);
        }
        for (index, term) in selected.terms.into_iter().enumerate() {
            let is_counted = index < selected.scored;
            let mut found = Vec::with_capacity(shelves.len());
            for shelf in shelves {
                found.push(if is_counted {
                    let totals = scoring.totals_of(shelf)?;
                    postings::mentions(shelf.connection, &term, &tuning.columns, &totals)?
                } else {
                    postings::once_each(shelf.connection, &term)?
                });
            }
            let count = found.iter().map(Vec::len).sum::<usize>() as f64;
            let weight = idf(count, scoring.ranked_as());
            for ((matches, mentions), shelf) in all.iter_mut().zip(found).zip(shelves) {
                let posting = Posting {
                    term: term.clone(),
                    mentions,
                    is_counted,
                };
                matches.add(posting, weight, shelf)?;
                matches.telling.push(scoring.idf(count));
                if index >= selected.telling {
                    matches.common |= 1 << index;
                }
            }
        }
        for matches in &mut all {
            matches.asked = scoring.asked(&matches.telling[..selected.telling], selected.unknown);
        }
        Ok(all)
    }

    fn nothing(scoring: &Scoring<'a>) -> Self {
        Self {
            list: Vec::new(),
            postings: Vec::new(),
            weights: Vec::new(),
            telling: Vec::new(),
            common: 0,
            asked: 0.0,
            scoring: scoring.clone(),
        }
    }

    /// Merges the matches of the next term, which are in the order of the passages like the list.
    fn add(&mut self, posting: Posting, weight: f64, shelf: &Shelf<'_>) -> Result<()> {
        let term: TermSet = 1 << self.postings.len();
        let mut passages = Passages::new(shelf.connection)?;
        let mut merged = Vec::with_capacity(self.list.len() + posting.mentions.len());
        let mut known = std::mem::take(&mut self.list).into_iter().peekable();
        for mention in &posting.mentions {
            while let Some(earlier) = known.next_if(|earlier| earlier.passage < mention.passage) {
                merged.push(earlier);
            }
            let mut entry = match known.next_if(|earlier| earlier.passage == mention.passage) {
                Some(earlier) => earlier,
                // A term that is not counted only adds to passages that have a rarer one.
                None if !posting.is_counted => continue,
                None => {
                    if !shelf.scope.is_everything()
                        && !shelf
                            .scope
                            .allows(passages.source(mention.passage)?, mention.passage)
                    {
                        continue;
                    }
                    Match {
                        passage: mention.passage,
                        bound: 0.0,
                        terms: [0; 3],
                    }
                }
            };
            entry.bound += weight * self.scoring.frequency(mention, posting.is_counted, 0.0);
            entry.terms[mention.form as usize] |= term;
            merged.push(entry);
        }
        merged.extend(known);
        self.list = merged;
        self.postings.push(posting);
        self.weights.push(weight);
        Ok(())
    }

    /// The best passages that `accept` lets through, at most `limit`. Looks up as few as possible.
    pub(super) fn best(
        &self,
        connection: &Connection,
        limit: usize,
        accept: &mut dyn FnMut(&Scored) -> Result<bool>,
    ) -> Result<Vec<Scored>> {
        let mut passages = Passages::new(connection)?;
        let unscored = self.list.iter().enumerate();
        let mut next: BinaryHeap<Next> = unscored
            .map(|(place, found)| Next {
                score: found.bound,
                passage: found.passage,
                state: State::Bound { place },
            })
            .collect();
        let mut best = Vec::new();
        while best.len() < limit
            && let Some(found) = next.pop()
        {
            match found.state {
                State::Bound { place } => {
                    let words = passages.words(found.passage)?;
                    next.push(Next {
                        score: self.score_with(&self.list[place], words),
                        state: State::Score,
                        ..found
                    });
                }
                State::Score => {
                    let scored = Scored {
                        passage: found.passage,
                        source: passages.source(found.passage)?,
                        score: found.score,
                    };
                    if accept(&scored)? {
                        best.push(scored);
                    }
                }
            }
        }
        Ok(best)
    }

    /// A score as a share of what the query asks for, which means about the same in every store: the score of a text of
    /// average length that has every term once.
    pub(super) fn share(&self, score: f64) -> f64 {
        self.scoring.share(score, self.asked)
    }

    /// The score of a passage with this many words.
    fn score_with(&self, found: &Match, words: u64) -> f64 {
        let length = self.scoring.length(words);
        let terms = self.postings.iter().zip(&self.weights).enumerate();
        terms
            .filter(|(index, _)| found.all() & (1 << index) != 0)
            .filter_map(|(_, (posting, weight))| {
                let mention = posting.mention(found.passage)?;
                Some(weight * self.scoring.frequency(mention, posting.is_counted, length))
            })
            .sum()
    }

    /// Scores the best passages again as parts of what they belong to, and brings them into the new order. A long turn is one
    /// text in several pieces: its score is that of the whole turn, with the words of all pieces and their length, and its
    /// pieces keep their order. The best piece alone would favour the turns with many.
    pub(super) fn refine(
        &self,
        connection: &Connection,
        best: &mut [(Rc<Candidate>, Scored)],
    ) -> Result<()> {
        for (candidate, scored) in &mut *best {
            if !candidate.is_piece {
                continue;
            }
            let pieces = pieces(connection, scored.source, candidate.n)?;
            let top = pieces.iter().map(|piece| self.score_of(piece));
            let top = top.fold(scored.score, f64::max);
            scored.score *= self.score_together(&pieces) / top;
        }
        best.sort_by_key(|(_, scored)| Reverse(*scored));
        Ok(())
    }

    fn score_together(&self, pieces: &[Piece]) -> f64 {
        let length = self
            .scoring
            .length(pieces.iter().map(|piece| piece.words).sum());
        let terms = self.postings.iter().zip(&self.weights);
        terms
            .map(|(posting, weight)| {
                let mentions = pieces.iter().filter_map(|piece| {
                    let mention = posting.mention(piece.passage)?;
                    Some(mention.times * self.scoring.weight_of(mention.form))
                });
                weight * self.scoring.saturated(mentions.sum(), length)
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

    fn score_of(&self, piece: &Piece) -> f64 {
        self.get(piece.passage)
            .map_or(0.0, |found| self.score_with(found, piece.words))
    }

    /// The piece of a turn, or the passage, that matches the query best; the first one if none does.
    pub(super) fn best_piece(
        &self,
        connection: &Connection,
        source: i64,
        n: u32,
    ) -> Result<Option<i64>> {
        let pieces = pieces(connection, source, n)?.into_iter();
        let best = pieces.reduce(|best, piece| {
            if self.score_of(&piece) > self.score_of(&best) {
                piece
            } else {
                best
            }
        });
        Ok(best.map(|piece| piece.passage))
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
        let terms = (found.all() & telling).count_ones();
        if terms == 0 {
            return None;
        }
        let forms = [Form::Longer, Form::Part, Form::Same].into_iter();
        let weight: f64 = forms
            .map(|form| {
                let terms = found.terms[form as usize] & telling;
                self.scoring.weight_of(form) * self.weight(terms)
            })
            .sum();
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
        for (index, Posting { term, .. }) in self.postings.iter().enumerate() {
            let is_named = |word| term.variants.iter().any(|variant| variant.finds(word));
            if words.split(' ').any(is_named) {
                found |= 1 << index;
            }
        }
        found
    }
}

impl Posting {
    fn mention(&self, passage: i64) -> Option<&Mention> {
        let at = self
            .mentions
            .binary_search_by_key(&passage, |mention| mention.passage);
        self.mentions.get(at.ok()?)
    }
}

/// A passage on its way to the best ones: first with the most it can score, then with its score.
#[derive(Clone, Copy)]
struct Next {
    score: f64,
    passage: i64,
    state: State,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Score,
    /// Comes before a score of the same height, because it may hide one that belongs in front.
    Bound {
        place: usize,
    },
}

impl Ord for Next {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then(self.state.cmp(&other.state))
            .then(other.passage.cmp(&self.passage))
    }
}

impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Next {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Next {}

/// A piece of a turn, with the number of its words.
struct Piece {
    passage: i64,
    words: u64,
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
            words: Tokens::of_passage(sizes).text,
        });
    }
    Ok(pieces)
}

/// How many words a passage has.
pub(super) fn words(connection: &Connection, passage: i64) -> Result<u64> {
    Passages::new(connection)?.words(passage)
}
