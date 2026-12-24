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
use crate::sources::Scope;
use crate::vectors::VectorCache;
use crate::{ItemKind, Reference, Result, Timestamp, Tuning, sources};

use candidates::{Candidate, Candidates};
use entities::EntityCard;
use lexical::{Evidence, Matches};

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

    /// An entity comes first when the query asks for nothing else, and otherwise after the passages: a summary of facts
    /// does not displace the text that answers the question.
    fn place(&self) -> u8 {
        match self {
            Self::Entity(card) if card.is_subject => 0,
            Self::Passage(_) => 1,
            Self::Entity(_) => 2,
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
    let scope = Scope::resolve(connection, &query.filter)?;
    let mut candidates = Candidates::new(connection, &scope);

    let gate = Gate::new(query, tuning);
    let matches = if query.channels.lexical {
        Matches::find(
            connection,
            &query.text,
            &languages,
            &scope,
            gate.lowest_evidence(),
            tuning,
        )?
    } else {
        Matches::default()
    };
    let lexical = candidates.best(
        tuning.candidates,
        tuning.candidates_per_source,
        |limit, accept| take_best(matches.scored(), limit, accept),
    )?;

    let mut dense = Vec::new();
    if query.channels.dense
        && let Some(vector) = &query.vector
        && let Some(index) = vectors.current(connection)?
    {
        dense = candidates.best(
            tuning.candidates,
            tuning.candidates_per_source,
            |limit, accept| index.nearest(vector, limit, &scope, accept),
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
            &matches,
        )?
    } else {
        entities::GraphResults::default()
    };

    let evidence_of =
        |passage: &Candidate| matches.evidence(passage.id, passage.author.as_deref(), &languages);
    let mut ranking = Ranking::new(query);
    let best_score = lexical.first().map_or(1.0, |best| best.score);
    for scored in lexical {
        if let Some(candidate) = candidates.get(scored.passage)?
            // Without evidence only the name of the author matched, which makes no turn a find.
            && evidence_of(&candidate).is_some()
        {
            ranking.add_passage(candidate, Channel::Lexical, Some(scored.score / best_score));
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

    // The passages of the facts are ranked before the cards that sum them up.
    if query.filter.allows_kind(ItemKind::Entity) {
        for card in graph.entities {
            ranking.add_entity(card);
        }
    }

    let mut found = ranking.found;
    found.retain_mut(|found| {
        let evidence = match &found.item {
            Item::Passage(passage) => evidence_of(passage),
            Item::Entity(_) => None,
        };
        found.scores.evidence = evidence.map(|evidence| evidence.share);
        gate.lets_through(found, evidence)
    });
    if query.channels.recency {
        add_recency(&mut found, &query.fusion);
    }
    // Stable: among equals the order of the channels decides.
    found.sort_by(|a, b| {
        let place = |found: &Found| found.item.place();
        place(a)
            .cmp(&place(b))
            .then(b.scores.fused.total_cmp(&a.scores.fused))
    });

    let mut packer = pack::Packer::new(connection, query.budget);
    for group in pack::group(found, query.limit, query.per_source) {
        packer.push(group)?;
    }
    for group in recent(connection, &mut candidates, query, packer.hits())? {
        packer.push(group)?;
    }
    Ok(packer.finish())
}

/// Decides what is good enough to return. Words in common are enough, or a similar vector where the caller has said what
/// similar means. A fact that has to do with the query is enough when somebody asked; in a strict search the passage it
/// was found in must also have words of the query.
struct Gate<'a> {
    mode: Mode,
    min_evidence: f64,
    min_terms: u32,
    min_similarity: Option<f64>,
    tuning: &'a Tuning,
}

impl<'a> Gate<'a> {
    fn new(query: &Query, tuning: &'a Tuning) -> Self {
        let (evidence, terms, similarity) = match query.mode {
            Mode::Ask => (tuning.ask_gate, 1, tuning.ask_similarity),
            Mode::Inject => (
                tuning.inject_gate,
                tuning.inject_min_terms,
                tuning.inject_similarity,
            ),
        };
        Self {
            mode: query.mode,
            min_evidence: query.min_evidence.unwrap_or(evidence),
            min_terms: match query.min_evidence {
                Some(_) => 1,
                None => u32::try_from(terms).unwrap_or(u32::MAX),
            },
            min_similarity: query.min_similarity.or(similarity),
            tuning,
        }
    }

    /// The least evidence that makes a difference to any passage.
    fn lowest_evidence(&self) -> f64 {
        self.min_evidence.min(self.tuning.ask_gate)
    }

    fn lets_through(&self, found: &Found, evidence: Option<Evidence>) -> bool {
        let has_words = evidence.is_some_and(|evidence| {
            evidence.share >= self.min_evidence && evidence.terms >= self.min_terms
        });
        let is_similar = found
            .scores
            .similarity
            .zip(self.min_similarity)
            .is_some_and(|(similarity, min)| similarity >= min);
        let from_graph = found.channels.contains(&Channel::Graph)
            && (matches!(found.item, Item::Entity(_))
                || self.mode == Mode::Ask
                || evidence.is_some_and(|evidence| evidence.share >= self.tuning.ask_gate));
        has_words || is_similar || from_graph
    }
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
    let sources = sources::list(
        connection,
        &query.filter,
        query.recent.saturating_add(shown.len()),
    )?;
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
