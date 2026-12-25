//! Makes one order out of those of the channels, and applies the weak preferences.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;

use super::candidates::Candidate;
use super::entities::EntityCard;
use super::{Channel, Found, Fusion, Item};
use crate::text::day_of;

/// How many days after a time the preference for it has fallen to about a third.
const DAYS_TO_TELL: f64 = 7.0;

/// Collects the channels' rankings by item. Items are kept in the order they were first found.
pub(super) struct Ranking<'a> {
    fusion: &'a Fusion,
    pub(super) found: Vec<Found>,
    /// By store and passage.
    places: HashMap<(usize, i64), usize>,
    /// Number of items, last rank and last score of each channel.
    ranks: HashMap<Channel, (usize, usize, f64)>,
}

impl<'a> Ranking<'a> {
    pub(super) fn new(fusion: &'a Fusion) -> Self {
        Self {
            fusion,
            found: Vec::new(),
            places: HashMap::new(),
            ranks: HashMap::new(),
        }
    }

    pub(super) fn add_entity(&mut self, store: usize, card: EntityCard) {
        self.found.push(Found::new(store, Item::Entity(card)));
        self.place(self.found.len() - 1, Channel::Graph, None);
    }

    /// Gives a passage the next place in the ranking of a channel. `score` is between 0 and 1; `None` for a channel
    /// that only has an order.
    pub(super) fn add_passage(
        &mut self,
        store: usize,
        candidate: Rc<Candidate>,
        channel: Channel,
        score: Option<f64>,
    ) -> &mut Found {
        let place = *self.places.entry((store, candidate.id)).or_insert_with(|| {
            self.found.push(Found::new(store, Item::Passage(candidate)));
            self.found.len() - 1
        });
        self.place(place, channel, score)
    }

    fn place(&mut self, place: usize, channel: Channel, score: Option<f64>) -> &mut Found {
        let (count, rank, last) = self.ranks.entry(channel).or_insert((0, 0, f64::NAN));
        *count += 1;
        let score = score.unwrap_or(1.0 / *count as f64);
        // Equal scores share a rank, so that the order of insertion does not decide between them.
        if score != *last {
            *rank = *count;
            *last = score;
        }
        let found = &mut self.found[place];
        found.scores.fused += contribution(self.fusion, channel, *rank, score);
        found.channels.push(channel);
        found
    }
}

fn contribution(fusion: &Fusion, channel: Channel, rank: usize, score: f64) -> f64 {
    let weights = fusion.channel_weights();
    let weight = match channel {
        Channel::Lexical => weights.lexical,
        Channel::Dense => weights.dense,
        Channel::Graph => weights.graph,
        Channel::Recency => weights.recency,
        Channel::Dates => weights.dates,
        Channel::Neighbours => weights.neighbours,
    };
    match fusion {
        Fusion::Rrf { k, .. } => weight / (k + rank as f64),
        Fusion::Weighted { .. } => weight * score,
    }
}

/// A weak preference for newer items among those that were found.
pub(super) fn add_recency(found: &mut [Found], fusion: &Fusion) {
    let mut newest: Vec<usize> = (0..found.len()).collect();
    newest.sort_by_key(|&index| Reverse(found[index].item.time()));
    let mut rank = 0;
    let mut previous = None;
    for (place, index) in newest.into_iter().enumerate() {
        // Items of the same time share a rank, so that recency says nothing about a corpus loaded in one go.
        let time = found[index].item.time();
        if previous != Some(time) {
            rank = place + 1;
            previous = Some(time);
        }
        found[index].scores.fused +=
            contribution(fusion, Channel::Recency, rank, 1.0 / rank as f64);
    }
}

/// A preference for what is from the days the query names, or from the weeks after them.
pub(super) fn add_dates(found: &mut [Found], fusion: &Fusion, days: &RangeInclusive<i64>) {
    let full = contribution(fusion, Channel::Dates, 1, 1.0);
    for found in found {
        let day = day_of(found.item.time());
        if day >= *days.start() {
            let later = (day - days.end()).max(0) as f64;
            found.scores.fused += full * (-later / DAYS_TO_TELL).exp();
        }
    }
}
