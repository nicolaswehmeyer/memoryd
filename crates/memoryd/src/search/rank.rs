//! Ranks what one store has, or several that are treated as one.

use std::cmp::Ordering;
use std::rc::Rc;

use super::candidates::{Candidate, Scored};
use super::confidence::{Scale, confidence};
use super::entities;
use super::fusion::{Ranking, add_dates, add_recency};
use super::gate::Gate;
use super::lexical::{Matches, Shelf};
use super::neighbours;
use super::speaker::Speaker;
use super::types::Asked;
use super::{Channel, Found, Item, Mode, Query, Reading};
use crate::text::{Tongues, asked_in, days_meant};
use crate::{ChannelWeights, Fusion, ItemKind, Result, Timestamp, vectors};

/// What a group of stores has, not yet in order.
pub(super) struct Ranked {
    pub(super) found: Vec<Found>,
    /// How well the best passage matches by its words, in a number that means the same in every store. `None` when none
    /// does.
    words: Option<f64>,
    /// `None` without vectors.
    nearest: Option<Nearest>,
}

/// The best vector of a group, and the average it stands out from.
#[derive(Clone, Copy)]
struct Nearest {
    similarity: f64,
    mean: vectors::Mean,
}

/// `readings` must not be empty. The tuning is that of the first.
pub(super) fn rank(
    readings: &mut [Reading<'_>],
    query: &Query,
    asked: Asked<'_>,
    phrasing: usize,
) -> Result<Ranked> {
    let now = query.now.unwrap_or_else(Timestamp::now);
    let first = readings[0].index;
    let present = readings.iter().map(|reading| reading.present);
    let present = present.fold(Tongues::default(), Tongues::union);
    let tuning = readings[0].tuning;
    let depth = tuning.candidates.max(query.depth());
    let per_source = tuning.candidates_per_source.max(query.per_source);

    let mut gates = Vec::with_capacity(readings.len());
    for reading in &*readings {
        gates.push(Gate::new(reading.connection, query, reading.tuning)?);
    }
    let needed = gates.iter().map(Gate::lowest_evidence);
    let needed = needed.fold(f64::INFINITY, f64::min);
    let scopes: Vec<_> = readings.iter().map(|r| r.candidates.scope()).collect();
    let shelves: Vec<Shelf<'_>> = readings
        .iter()
        .zip(&scopes)
        .map(|(reading, scope)| Shelf {
            connection: reading.connection,
            scope,
        })
        .collect();
    let words = if query.channels.lexical {
        asked.text
    } else {
        ""
    };
    let matches = Matches::find(&shelves, words, present, needed, tuning)?;
    let evidence_of = |found: &Found| match &found.item {
        Item::Passage(passage) => matches[found.store - first].evidence(passage.id),
        Item::Entity(_) => None,
    };

    let mut lexical = Vec::new();
    let mut dense = Vec::new();
    let mut mean = vectors::Mean::default();
    let mut graph = Vec::new();
    for (reading, matches) in readings.iter_mut().zip(&matches) {
        let connection = reading.connection;
        let candidates = &mut reading.candidates;
        let mut found = Vec::new();
        for scored in candidates.best(depth, per_source, |limit, accept| {
            matches.best(connection, limit, accept)
        })? {
            if let Some(candidate) = candidates.get(scored.passage)?
                // Without evidence only the name of the author matched, or words that are everywhere.
                && matches
                    .evidence(candidate.id)
                    .is_some()
            {
                found.push((candidate, scored));
            }
        }
        matches.refine(connection, &mut found)?;
        lexical.extend(found.into_iter().map(|found| (reading.index, found)));

        if query.channels.dense
            && let Some(vector) = asked.vector
            && let Some(index) = reading.cache.current(connection)?
        {
            let scope = candidates.scope();
            let nearest = candidates.best(depth, per_source, |limit, accept| {
                let (nearest, of_store) = index.nearest(vector, limit, &scope, accept)?;
                mean += of_store;
                Ok(nearest)
            })?;
            for scored in nearest {
                if let Some(candidate) = candidates.get(scored.passage)? {
                    dense.push((reading.index, (candidate, scored)));
                }
            }
        }
        if query.channels.graph {
            graph.push((
                reading.index,
                entities::find(
                    connection,
                    asked.text,
                    present,
                    now,
                    &query.filter,
                    tuning.graph_edges,
                    matches,
                )?,
            ));
        }
    }
    in_one_order(&mut lexical);
    in_one_order(&mut dense);

    let mut ranking = Ranking::new(&query.fusion);
    let best_score = lexical.first().map_or(1.0, |(_, (_, best))| best.score);
    let best_words = lexical
        .first()
        .map(|(store, (_, best))| matches[store - first].share(best.score));
    for (store, (candidate, scored)) in lexical {
        let score = Some(scored.score / best_score);
        ranking.add_passage(store, candidate, Channel::Lexical, score);
    }
    let average = mean.value();
    let best_similarity = dense.first().map(|(_, (_, best))| best.score);
    for (store, (candidate, scored)) in dense {
        let above = (scored.score - average).max(0.0);
        let most = best_similarity.unwrap_or(1.0) - average;
        // When all are equally similar, every one is the best.
        let score = if most > 0.0 { above / most } else { 1.0 };
        let found = ranking.add_passage(store, candidate, Channel::Dense, Some(score));
        found.scores.similarity = Some(scored.score);
    }
    for (store, facts) in graph {
        for passage in facts.passages {
            if let Some(candidate) = readings[store - first].candidates.get(passage)? {
                ranking.add_passage(store, candidate, Channel::Graph, None);
            }
        }
        // The passages of the facts are ranked before the cards that sum them up.
        if query.filter.allows_kind(ItemKind::Entity) {
            for card in facts.entities {
                ranking.add_entity(store, card);
            }
        }
    }

    let mut threshold = None;
    for reading in &*readings {
        threshold = threshold.or(vectors::min_similarity(reading.connection)?);
    }
    let scale = threshold
        .filter(|_| best_similarity.is_some())
        .map(|threshold| Scale { average, threshold });
    let authors = ranking.found.iter().filter_map(|found| found.item.author());
    let speaker = Speaker::named(asked.text, authors, present);
    let is_by_other = |item: &Item| {
        let speaker = speaker.as_ref();
        speaker.is_some_and(|speaker| speaker.is_other(item.author()))
    };
    let mut found = Vec::with_capacity(ranking.found.len());
    for mut item in ranking.found {
        let evidence = evidence_of(&item);
        item.scores.evidence = evidence.map(|evidence| evidence.share);
        if matches!(item.item, Item::Passage(_)) {
            let evidence = item.scores.evidence.unwrap_or(0.0);
            let is_by_other = is_by_other(&item.item);
            let sure = confidence(evidence, item.scores.similarity, scale, is_by_other);
            item.scores.confidence = Some(sure);
        }
        let place = item.store - first;
        if gates[place].lets_through(readings[place].connection, &item, evidence)? {
            found.push(item);
        }
    }
    if query.channels.recency {
        add_recency(&mut found, &query.fusion);
    }
    if query.channels.dates
        && let Some(days) = days_meant(asked.text, &asked_in(asked.text, present).languages(), now)
    {
        add_dates(&mut found, &query.fusion, &days);
    }
    if query.channels.neighbours {
        let share = query.fusion.channel_weights().neighbours;
        // A caller who says what is good enough gets nothing that is not.
        let new = query.mode == Mode::Ask
            && query.min_evidence.is_none()
            && query.min_similarity.is_none()
            && query.min_confidence.is_none();
        neighbours::add(readings, &mut found, share, new)?;
    }
    for found in &mut found {
        // What stands beside a hit came in later.
        found.phrasing = phrasing;
        if is_by_other(&found.item) {
            found.scores.fused *= tuning.other_speakers;
        }
    }
    Ok(Ranked {
        found,
        words: best_words,
        nearest: best_similarity.map(|similarity| Nearest { similarity, mean }),
    })
}

/// Brings the lists of several stores into one. Each is in order already.
fn in_one_order(found: &mut [(usize, (Rc<Candidate>, Scored))]) {
    found.sort_by(|(a_store, (_, a)), (b_store, (_, b))| {
        if a_store == b_store {
            return Ordering::Equal;
        }
        b.score.total_cmp(&a.score).then(a_store.cmp(b_store))
    });
}

/// What the scores of a group are multiplied by at least: a group with nothing good in it goes to the end, and still has an
/// order.
const LEAST_STRENGTH: f64 = 0.001;

/// Puts groups that were ranked apart into one list. Within a group the order stays what it is: only the group as a whole
/// is moved, by how well its best passages match compared with those of the others.
pub(super) fn merge(groups: Vec<Ranked>, fusion: &Fusion) -> Vec<Found> {
    let ChannelWeights { lexical, dense, .. } = *fusion.channel_weights();
    let mut mean = vectors::Mean::default();
    for nearest in groups.iter().filter_map(|group| group.nearest) {
        mean += nearest.mean;
    }
    // How far the nearest vector is above the average of all stores. That of a single one says nothing when it has few.
    let likeness = |group: &Ranked| {
        let nearest = group.nearest?;
        Some((nearest.similarity - mean.value()).max(0.0))
    };
    let most = |of: &dyn Fn(&Ranked) -> Option<f64>| {
        let values = groups.iter().filter_map(of);
        values.fold(f64::MIN_POSITIVE, f64::max)
    };
    let (most_words, most_likeness) = (most(&|group| group.words), most(&likeness));
    let is_alone = groups.len() == 1;
    let mut all = Vec::new();
    for mut group in groups {
        // A store without vectors is judged by its words alone, and one with neither by nothing.
        let parts = [
            group.words.map(|words| (lexical, words / most_words)),
            likeness(&group).map(|likeness| (dense, likeness / most_likeness)),
        ];
        let parts = parts.into_iter().flatten();
        let (weight, sum) = parts.fold((0.0, 0.0), |(weight, sum), (of, value)| {
            (weight + of, sum + of * value)
        });
        let strength = if is_alone || weight == 0.0 {
            1.0
        } else {
            (sum / weight).max(LEAST_STRENGTH)
        };
        // In its order before it is scaled, which can make two scores equal that hardly differ.
        in_order(&mut group.found);
        for mut found in group.found {
            found.scores.fused *= strength;
            all.push(found);
        }
    }
    all
}

/// Brings what was found into the order of its scores. Stable: among equals the order of the channels decides.
pub(super) fn in_order(found: &mut [Found]) {
    found.sort_by(|a, b| b.scores.fused.total_cmp(&a.scores.fused));
}
