//! Which terms of a query are worth reading, and what they and their mentions weigh.

use super::Shelf;
use super::postings::{self, Mention};
use crate::db::index::{self, Totals};
use crate::text::Term;
use crate::{Language, Result, Tuning};

/// A store with fewer passages is ranked as if it had this many, so that a word in two of three passages has some weight.
const FEWEST_PASSAGES: f64 = 100.0;

/// The numbers behind the formulas, for one store or for several that are searched as one.
#[derive(Clone)]
pub(super) struct Scoring<'a> {
    passages: f64,
    /// Words of the average passage.
    average_length: f64,
    /// Size of the store for the evidence.
    collection: f64,
    /// What a match counts that is not the word itself but one it starts or ends.
    longer_weight: f64,
    tuning: &'a Tuning,
}

pub(super) struct Selected {
    /// From the rarest on.
    pub(super) terms: Vec<Term>,
    /// With the sum of the matches of their variants.
    matches: Vec<i64>,
    /// How many of them, from the first on, count as evidence.
    pub(super) telling: usize,
    /// How many of them, from the first on, are scored in full.
    pub(super) scored: usize,
    /// Number of terms that occur nowhere in the store.
    pub(super) unknown: usize,
}

impl<'a> Scoring<'a> {
    pub(super) fn new(
        shelves: &[Shelf<'_>],
        languages: &[Language],
        tuning: &'a Tuning,
    ) -> Result<Self> {
        let (mut passages, mut words) = (0, 0);
        for shelf in shelves {
            let totals = index::totals(shelf.connection)?;
            passages += totals.passages;
            words += totals.tokens.text;
        }
        Ok(Self {
            passages: passages as f64,
            // A store can have passages with nothing but hints.
            average_length: (words as f64 / passages.max(1) as f64).max(1.0),
            collection: passages.max(tuning.min_collection) as f64,
            longer_weight: if languages.iter().any(|language| language.joins_words()) {
                tuning.part_weight
            } else {
                tuning.prefix_weight
            },
            tuning,
        })
    }

    pub(super) fn totals_of(&self, shelf: &Shelf<'_>) -> Result<Totals> {
        index::totals(shelf.connection)
    }

    pub(super) fn longer_weight(&self) -> f64 {
        self.longer_weight
    }

    /// The size of the store for the order.
    pub(super) fn ranked_as(&self) -> f64 {
        self.passages.max(FEWEST_PASSAGES)
    }

    /// Number of matches from which on a term is common. In a store of a few passages a word that occurs in two of them
    /// is not.
    fn common(&self) -> f64 {
        let passages = self.ranked_as();
        (self.tuning.common_term_share * passages).clamp(0.0, passages)
    }

    /// The rarest terms. While a rarer one remains, a common one is dropped, or only helps with the order if it has so few
    /// matches that reading them costs next to nothing.
    pub(super) fn select(&self, shelves: &[Shelf<'_>], terms: Vec<Term>) -> Result<Selected> {
        let common = self.common();
        let cheap = i64::try_from(self.tuning.common_matches).unwrap_or(i64::MAX);
        // Counting a common term to the end would cost more than searching the rare ones.
        let enough = (common as i64).max(cheap).saturating_add(1);
        let count = |term: &Term, enough| -> Result<i64> {
            let count = |shelf: &Shelf<'_>| postings::count(shelf.connection, term, enough);
            shelves.iter().map(count).sum()
        };
        let mut unknown = 0;
        let mut counted = Vec::with_capacity(terms.len());
        for mut term in terms {
            keep_one_split(shelves, &mut term)?;
            match count(&term, enough)? {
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
                *matches = count(term, i64::MAX)?;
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
        let telling = if has_rare {
            rare.count()
        } else {
            counted.len()
        };
        let (matches, terms) = counted.into_iter().unzip();
        Ok(Selected {
            terms,
            matches,
            telling,
            scored,
            unknown,
        })
    }

    /// The evidence of a passage with every term, or a little more: variants can share matches, and a term has at least
    /// as many as the average of its variants.
    pub(super) fn best_evidence(&self, selected: &Selected) -> f64 {
        let terms = selected.terms.iter().zip(&selected.matches);
        let weights: Vec<f64> = terms
            .take(selected.telling)
            .map(|(term, matches)| self.idf(*matches as f64 / term.alternatives() as f64))
            .collect();
        weights.iter().sum::<f64>() / self.asked(&weights, selected.unknown)
    }

    /// The weight a passage has to match for an evidence of 1.
    pub(super) fn asked(&self, weights: &[f64], unknown: usize) -> f64 {
        let mut weights: Vec<f64> = weights.to_vec();
        weights.extend(std::iter::repeat_n(self.idf(1.0), unknown));
        weights.sort_by(|a, b| b.total_cmp(a));
        let asked: f64 = weights.iter().take(self.tuning.evidence_terms.max(1)).sum();
        // A query with nothing but words that are everywhere asks for less than one that says something. With this
        // floor such words give the evidence they are worth, down to none for a word in every passage.
        asked.max(self.idf(self.common()))
    }

    /// The length of a text with this many words, relative to the average.
    pub(super) fn length(&self, words: u64) -> f64 {
        words as f64 / self.average_length
    }

    /// What a mention counts: less when it is only a longer word.
    pub(super) fn weight_of(&self, mention: &Mention) -> f64 {
        if mention.is_exact {
            1.0
        } else {
            self.longer_weight
        }
    }

    /// The part of the score of a term that comes from the passage, between 0 and `k1 + 1`. With no length it is the
    /// most that the mention can give.
    pub(super) fn frequency(&self, mention: &Mention, is_counted: bool, length: f64) -> f64 {
        if is_counted {
            self.weight_of(mention) * self.saturated(mention.times, length)
        } else {
            1.0
        }
    }

    /// How much this many mentions count in a text of this length.
    pub(super) fn saturated(&self, times: f64, length: f64) -> f64 {
        let k1 = self.tuning.saturation;
        let average = self.average_length;
        let b = self.tuning.length_penalty * average / (average + self.tuning.length_prior);
        if times == 0.0 {
            return 0.0;
        }
        times * (k1 + 1.0) / (times + k1 * (1.0 - b + b * length))
    }

    /// How much of what a query asks for a score is, where `asked` is the weight of an evidence of 1.
    pub(super) fn share(&self, score: f64, asked: f64) -> f64 {
        score / (asked * self.saturated(1.0, 1.0)).max(f64::MIN_POSITIVE)
    }

    /// The weight of a term as evidence.
    pub(super) fn idf(&self, matches: f64) -> f64 {
        idf(matches, self.collection)
    }
}

pub(super) fn idf(matches: f64, collection: f64) -> f64 {
    ((collection - matches + 0.5) / (matches + 0.5)).ln_1p()
}

/// Takes a compound of the query apart where there is a passage with both sides, and nowhere else.
fn keep_one_split(shelves: &[Shelf<'_>], term: &mut Term) -> Result<()> {
    for split in std::mem::take(&mut term.splits) {
        for shelf in shelves {
            if postings::has_both(shelf.connection, &split)? {
                term.splits.push(split);
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scoring(tuning: &Tuning, passages: f64) -> Scoring<'_> {
        Scoring {
            passages,
            average_length: 100.0,
            collection: passages,
            longer_weight: tuning.prefix_weight,
            tuning,
        }
    }

    #[test]
    fn no_length_gives_the_most_a_mention_can_give() {
        let tuning = Tuning::default();
        let scoring = scoring(&tuning, 1000.0);
        for times in [0.5, 1.0, 9.0] {
            let most = scoring.saturated(times, 0.0);
            for length in [0.01, 1.0, 30.0] {
                assert!(scoring.saturated(times, length) < most);
            }
            assert!(most <= tuning.saturation + 1.0);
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
