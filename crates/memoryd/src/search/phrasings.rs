//! One list from the searches for several phrasings of a question.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use super::{Channel, Found, Item};

/// Every item once, in the best place that any phrasing gives it, with the best of its other numbers. Nothing adds up: an
/// item that several phrasings find a little of is no better than the best of these matches.
pub(super) fn once_each(found: Vec<Found>) -> Vec<Found> {
    let mut places: HashMap<(usize, bool, i64), usize> = HashMap::new();
    let mut once: Vec<Found> = Vec::new();
    for next in found {
        let key = match &next.item {
            Item::Passage(candidate) => (next.store, true, candidate.id),
            Item::Entity(card) => (next.store, false, card.id),
        };
        match places.entry(key) {
            Entry::Vacant(place) => {
                place.insert(once.len());
                once.push(next);
            }
            Entry::Occupied(place) => unite(&mut once[*place.get()], next),
        }
    }
    once
}

fn unite(known: &mut Found, mut other: Found) {
    if other.scores.fused > known.scores.fused {
        std::mem::swap(known, &mut other);
    }
    let best = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let (known_scores, scores) = (&mut known.scores, other.scores);
    known_scores.evidence = best(known_scores.evidence, scores.evidence);
    known_scores.similarity = best(known_scores.similarity, scores.similarity);
    known_scores.confidence = best(known_scores.confidence, scores.confidence);
    for channel in other.channels {
        if !known.channels.contains(&channel) {
            known.channels.push(channel);
        }
    }
    // Who is beside a hit for one phrasing and a hit for another one is a hit.
    if known.channels.len() > 1 {
        known
            .channels
            .retain(|channel| *channel != Channel::Neighbours);
    }
}
