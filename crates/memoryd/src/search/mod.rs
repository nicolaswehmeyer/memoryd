//! Runs the channels, fuses their rankings and decides what is good enough to return.

mod candidates;
mod entities;
mod lexical;
mod pack;
mod types;

pub use types::{Channel, ChannelWeights, Channels, Fusion, Hit, Mode, Query, Scores};

pub(crate) use candidates::{Scored, take_best};

use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

use rusqlite::Connection;

use crate::db::meta;
use crate::vectors::VectorCache;
use crate::{ItemKind, Reference, Result, Timestamp, Tuning, sources};

use candidates::{Candidate, Candidates};
use entities::EntityCard;

/// Something that can become a hit.
enum Item {
    Passage(Rc<Candidate>),
    Entity(EntityCard),
}

impl Item {
    fn time(&self) -> Timestamp {
        match self {
            Self::Passage(candidate) => candidate.time,
            Self::Entity(card) => card.time,
        }
    }
}

/// An item with everything the channels said about it.
struct Found {
    item: Item,
    channels: Vec<Channel>,
    scores: Scores,
}

pub(crate) fn search(
    connection: &Connection,
    tuning: &Tuning,
    vectors: &VectorCache,
    query: &Query,
) -> Result<Vec<Hit>> {
    query.validate()?;
    let languages = meta::languages(connection)?;
    let now = query.now.unwrap_or_else(Timestamp::now);
    let mut candidates = Candidates::new(connection, &query.filter);

    let evidence = if query.channels.lexical {
        lexical::evidence(connection, &query.text, &languages, tuning)?
    } else {
        HashMap::new()
    };
    let scores = evidence
        .iter()
        .map(|(&passage, &score)| Scored { passage, score })
        .collect();
    let lexical = candidates.best(
        tuning.candidates,
        tuning.candidates_per_source,
        |limit, accept| take_best(scores, limit, accept),
    )?;

    let mut dense = Vec::new();
    if query.channels.dense
        && let Some(vector) = &query.vector
        && let Some(index) = vectors.current(connection)?
    {
        dense = candidates.best(
            tuning.candidates,
            tuning.candidates_per_source,
            |limit, accept| index.nearest(vector, limit, accept),
        )?;
    }

    let graph = if query.channels.graph {
        entities::find(
            connection,
            &query.text,
            &languages,
            now,
            &query.filter,
            tuning.graph_edges,
            &evidence,
        )?
    } else {
        entities::GraphResults::default()
    };

    let mut ranking = Ranking::new(query);
    if query.filter.allows_kind(ItemKind::Entity) {
        for card in graph.entities {
            ranking.add_entity(card);
        }
    }
    let best_evidence = lexical.first().map_or(1.0, |best| best.score);
    for scored in lexical {
        if let Some(candidate) = candidates.get(scored.passage)? {
            ranking.add_passage(
                candidate,
                Channel::Lexical,
                Some(scored.score / best_evidence),
            );
        }
    }
    for scored in dense {
        if let Some(candidate) = candidates.get(scored.passage)? {
            let found = ranking.add_passage(candidate, Channel::Dense, Some(scored.score.max(0.0)));
            found.scores.similarity = Some(scored.score);
        }
    }
    for passage in graph.passages {
        if let Some(candidate) = candidates.get(passage)? {
            ranking.add_passage(candidate, Channel::Graph, None);
        }
    }

    let mut found = ranking.finish(&evidence);
    found.retain(|found| is_good_enough(found, query, tuning));
    if query.channels.recency {
        add_recency(&mut found, &query.fusion);
    }
    // Stable: among equals the order of the channels decides.
    found.sort_by(|a, b| b.scores.fused.total_cmp(&a.scores.fused));

    let mut packer = pack::Packer::new(connection, query.budget);
    for group in pack::group(found, query.limit, query.per_source) {
        packer.push(group)?;
    }
    for group in recent(connection, &mut candidates, query, packer.hits())? {
        packer.push(group)?;
    }
    Ok(packer.finish())
}

/// The gate. Words in common or a similar vector are enough. A fact found in the passage about an entity the query
/// names is enough when somebody asked; in a strict search the passage must also have a word of the query.
fn is_good_enough(found: &Found, query: &Query, tuning: &Tuning) -> bool {
    let (evidence, similarity) = match query.mode {
        Mode::Ask => (tuning.ask_gate, tuning.ask_similarity),
        Mode::Inject => (tuning.inject_gate, tuning.inject_similarity),
    };
    let min_evidence = query.min_evidence.unwrap_or(evidence);
    let min_similarity = query.min_similarity.unwrap_or(similarity);
    let has_evidence = |gate: f64| found.scores.evidence.is_some_and(|value| value >= gate);
    let from_graph = found.channels.contains(&Channel::Graph)
        && (matches!(found.item, Item::Entity(_))
            || query.mode == Mode::Ask
            || has_evidence(tuning.ask_gate));
    has_evidence(min_evidence)
        || found
            .scores
            .similarity
            .is_some_and(|value| value >= min_similarity)
        || from_graph
}

/// Collects the channels' rankings by item. Items are kept in the order they were first found.
struct Ranking<'a> {
    fusion: &'a Fusion,
    found: Vec<Found>,
    by_passage: HashMap<i64, usize>,
    /// Number of items, last rank and last score of each channel.
    ranks: HashMap<Channel, (usize, usize, f64)>,
}

impl<'a> Ranking<'a> {
    fn new(query: &'a Query) -> Self {
        Self {
            fusion: &query.fusion,
            found: Vec::new(),
            by_passage: HashMap::new(),
            ranks: HashMap::new(),
        }
    }

    fn add_entity(&mut self, card: EntityCard) {
        self.found.push(Found {
            item: Item::Entity(card),
            channels: Vec::new(),
            scores: Scores::default(),
        });
        self.place(self.found.len() - 1, Channel::Graph, None);
    }

    /// Gives a passage the next place in the ranking of a channel. `score` is between 0 and 1; `None` for a channel
    /// that only has an order.
    fn add_passage(
        &mut self,
        candidate: Rc<Candidate>,
        channel: Channel,
        score: Option<f64>,
    ) -> &mut Found {
        let index = *self.by_passage.entry(candidate.id).or_insert_with(|| {
            self.found.push(Found {
                item: Item::Passage(candidate),
                channels: Vec::new(),
                scores: Scores::default(),
            });
            self.found.len() - 1
        });
        self.place(index, channel, score)
    }

    fn place(&mut self, index: usize, channel: Channel, score: Option<f64>) -> &mut Found {
        let (count, rank, last) = self.ranks.entry(channel).or_insert((0, 0, f64::NAN));
        *count += 1;
        let score = score.unwrap_or(1.0 / *count as f64);
        // Equal scores share a rank, so that the order of insertion does not decide between them.
        if score != *last {
            *rank = *count;
            *last = score;
        }
        let found = &mut self.found[index];
        found.scores.fused += contribution(self.fusion, channel, *rank, score);
        found.channels.push(channel);
        found
    }

    fn finish(mut self, evidence: &HashMap<i64, f64>) -> Vec<Found> {
        for found in &mut self.found {
            if let Item::Passage(candidate) = &found.item {
                found.scores.evidence = evidence.get(&candidate.id).copied();
            }
        }
        self.found
    }
}

fn contribution(fusion: &Fusion, channel: Channel, rank: usize, score: f64) -> f64 {
    let (Fusion::Rrf { weights, .. } | Fusion::Weighted { weights }) = fusion;
    let weight = match channel {
        Channel::Lexical => weights.lexical,
        Channel::Dense => weights.dense,
        Channel::Graph => weights.graph,
        Channel::Recency => weights.recency,
    };
    match fusion {
        Fusion::Rrf { k, .. } => weight / (k + rank as f64),
        Fusion::Weighted { .. } => weight * score,
    }
}

/// A weak preference for newer items among those that were found.
fn add_recency(found: &mut [Found], fusion: &Fusion) {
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

/// The most recently updated sources that are not among the hits yet.
fn recent(
    connection: &Connection,
    candidates: &mut Candidates<'_>,
    query: &Query,
    hits: &[Hit],
) -> Result<Vec<pack::Group>> {
    if query.recent == 0 {
        return Ok(Vec::new());
    }
    let shown: Vec<&str> = hits
        .iter()
        .filter_map(|hit| hit.source.as_deref())
        .collect();
    let sources = sources::list(connection, &query.filter, query.recent + shown.len())?;
    let mut groups = Vec::new();
    for source in sources {
        if groups.len() == query.recent {
            break;
        }
        if shown.contains(&source.id.as_str()) {
            continue;
        }
        // The start of a document, the last turn of a conversation.
        let passage: Option<i64> = connection
            .prepare_cached(
                "SELECT id FROM passages WHERE source_id = (SELECT id FROM sources WHERE name = ?1) \
                 ORDER BY n * (?2 = 'conversation') DESC, position LIMIT 1",
            )?
            .query_map([source.id.as_str(), source.kind.as_str()], |row| row.get(0))?
            .next()
            .transpose()?;
        let Some(passage) = passage else { continue };
        if let Some(candidate) = candidates.get(passage)? {
            groups.push(pack::Group::single(Found {
                item: Item::Passage(candidate),
                channels: vec![Channel::Recency],
                scores: Scores::default(),
            }));
        }
    }
    Ok(groups)
}

fn reference(item: &Item) -> Reference {
    match item {
        Item::Passage(candidate) => candidate.reference(),
        Item::Entity(card) => Reference::Entity {
            id: card.entity.id.clone(),
        },
    }
}
