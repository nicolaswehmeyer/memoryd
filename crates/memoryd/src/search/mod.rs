//! Runs the channels, fuses their rankings and decides what is good enough to return.

mod candidates;
mod confidence;
mod entities;
mod lexical;
mod neighbours;
mod pack;
mod speaker;
mod types;

pub use types::{Channel, ChannelWeights, Channels, Fusion, Hit, Mode, Query, Scores};

pub(crate) use candidates::{Scored, take_best};

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::rc::Rc;

use rusqlite::Connection;

use crate::db::meta;
use crate::hooks::check_count;
use crate::sources::Scope;
use crate::text::{day_of, days_meant};
use crate::vectors::{self, VectorCache};
use crate::{Error, ItemKind, Reference, Reranker, Result, Timestamp, Tuning, sources};

use candidates::{Candidate, Candidates};
use confidence::{Scale, confidence};
use entities::EntityCard;
use lexical::{Evidence, Matches, Shelf};
use speaker::Speaker;

/// How many days after a time the preference for it has fallen to about a third.
const DAYS_TO_TELL: f64 = 7.0;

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

    fn author(&self) -> Option<&str> {
        match self {
            Self::Passage(candidate) => candidate.author.as_deref(),
            Self::Entity(_) => None,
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

impl Found {
    fn new(item: Item) -> Self {
        Self {
            item,
            channels: Vec::new(),
            scores: Scores::default(),
        }
    }
}

pub(crate) fn search(
    connection: &Connection,
    tuning: &Tuning,
    cache: &VectorCache,
    query: &Query,
    reranker: Option<(&dyn Reranker, usize)>,
) -> Result<Vec<Hit>> {
    query.validate()?;
    let languages = meta::languages(connection)?;
    let now = query.now.unwrap_or_else(Timestamp::now);
    let scope = Scope::resolve(connection, &query.filter)?;
    let mut candidates = Candidates::new(connection, &scope);

    let depth = tuning.candidates.max(query.depth());
    let per_source = tuning.candidates_per_source.max(query.per_source);
    let gate = Gate::new(connection, query, tuning)?;
    let shelf = Shelf {
        connection,
        scope: &scope,
    };
    let words = if query.channels.lexical {
        query.text.as_str()
    } else {
        ""
    };
    let needed = gate.lowest_evidence();
    let matches = Matches::find(&[shelf], words, &languages, needed, tuning)?.remove(0);
    let mut lexical = Vec::new();
    for scored in candidates.best(depth, per_source, |limit, accept| {
        matches.best(connection, limit, accept)
    })? {
        if let Some(candidate) = candidates.get(scored.passage)?
            // Without evidence only the name of the author matched, or words that are everywhere.
            && matches
                .evidence(candidate.id, candidate.author.as_deref(), &languages)
                .is_some()
        {
            lexical.push((candidate, scored));
        }
    }
    matches.refine(connection, &mut lexical)?;

    let (mut dense, mut average_similarity) = (Vec::new(), 0.0);
    if query.channels.dense
        && let Some(vector) = &query.vector
        && let Some(index) = cache.current(connection)?
    {
        dense = candidates.best(depth, per_source, |limit, accept| {
            let (nearest, average) = index.nearest(vector, limit, &scope, accept)?;
            average_similarity = average;
            Ok(nearest)
        })?;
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
    let best_score = lexical.first().map_or(1.0, |(_, best)| best.score);
    for (candidate, scored) in lexical {
        ranking.add_passage(candidate, Channel::Lexical, Some(scored.score / best_score));
    }
    let best_similarity = dense.first().map(|best| best.score);
    for scored in dense {
        if let Some(candidate) = candidates.get(scored.passage)? {
            let above = (scored.score - average_similarity).max(0.0);
            let most = best_similarity.unwrap_or(1.0) - average_similarity;
            // When all are equally similar, every one is the best.
            let score = if most > 0.0 { above / most } else { 1.0 };
            let found = ranking.add_passage(candidate, Channel::Dense, Some(score));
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

    let scale = vectors::min_similarity(connection)?
        .filter(|_| best_similarity.is_some())
        .map(|threshold| Scale {
            average: average_similarity,
            threshold,
        });
    let found = ranking.found;
    let authors = found.iter().filter_map(|found| found.item.author());
    let speaker = Speaker::named(&query.text, authors, &languages);
    let is_by_other = |item: &Item| {
        let speaker = speaker.as_ref();
        speaker.is_some_and(|speaker| speaker.is_other(item.author()))
    };
    let mut passing = Vec::with_capacity(found.len());
    for mut found in found {
        let evidence = match &found.item {
            Item::Passage(passage) => evidence_of(passage),
            Item::Entity(_) => None,
        };
        found.scores.evidence = evidence.map(|evidence| evidence.share);
        if matches!(found.item, Item::Passage(_)) {
            let evidence = found.scores.evidence.unwrap_or(0.0);
            let similarity = found.scores.similarity;
            let is_by_other = is_by_other(&found.item);
            found.scores.confidence = Some(confidence(evidence, similarity, scale, is_by_other));
        }
        let is_sure = query
            .min_confidence
            .is_none_or(|min| found.scores.confidence.is_some_and(|found| found >= min));
        if is_sure && gate.lets_through(connection, &found, evidence)? {
            passing.push(found);
        }
    }
    let mut found = passing;
    if query.channels.recency {
        add_recency(&mut found, &query.fusion);
    }
    if query.channels.dates
        && let Some(days) = days_meant(&query.text, &languages, now)
    {
        add_dates(&mut found, &query.fusion, &days);
    }
    if query.channels.neighbours {
        let (Fusion::Rrf { weights, .. } | Fusion::Weighted { weights }) = query.fusion;
        // A caller who says what is good enough gets nothing that is not.
        let new = query.mode == Mode::Ask
            && query.min_evidence.is_none()
            && query.min_similarity.is_none()
            && query.min_confidence.is_none();
        neighbours::add(
            connection,
            &mut candidates,
            &mut found,
            weights.neighbours,
            new,
        )?;
    }
    for found in &mut found {
        if is_by_other(&found.item) {
            found.scores.fused *= tuning.other_speakers;
        }
    }
    // Stable: among equals the order of the channels decides.
    found.sort_by(|a, b| b.scores.fused.total_cmp(&a.scores.fused));
    if let Some((reranker, depth)) = reranker {
        rerank(connection, &mut found, &query.text, reranker, depth)?;
    }
    found.sort_by_key(|found| found.item.place());

    let mut packer = pack::Packer::new(connection, query.budget.unwrap_or(usize::MAX));
    packer.fill(found, query.most_hits(), query.per_source)?;
    for found in recent(connection, &mut candidates, query, &packer.sources())? {
        packer.push(found)?;
    }
    packer.finish(query.metadata)
}

/// Decides what is good enough to return. Words in common are enough. A near vector and a fact that has to do with the
/// query are enough when somebody asked. In a strict search the vector must be as similar as the caller or the store
/// says, and the passage the fact was found in must also have words of the query.
struct Gate<'a> {
    mode: Mode,
    min_evidence: f64,
    /// The same for a short passage with several terms, where that is less.
    short: Option<f64>,
    min_terms: u32,
    min_similarity: Option<f64>,
    tuning: &'a Tuning,
}

impl<'a> Gate<'a> {
    fn new(connection: &Connection, query: &Query, tuning: &'a Tuning) -> Result<Self> {
        let (evidence, terms, similarity) = match query.mode {
            Mode::Ask => {
                let similarity = tuning.ask_similarity.unwrap_or(f64::NEG_INFINITY);
                (tuning.ask_gate, 1, Some(similarity))
            }
            Mode::Inject => (
                tuning.inject_gate,
                tuning.inject_min_terms,
                match tuning.inject_similarity {
                    None => vectors::min_similarity(connection)?,
                    chosen => chosen,
                },
            ),
        };
        Ok(Self {
            mode: query.mode,
            min_evidence: query.min_evidence.unwrap_or(evidence),
            short: (query.mode == Mode::Inject && query.min_evidence.is_none())
                .then_some(tuning.inject_gate_short),
            min_terms: match query.min_evidence {
                Some(_) => 1,
                None => u32::try_from(terms).unwrap_or(u32::MAX),
            },
            min_similarity: query.min_similarity.or(similarity),
            tuning,
        })
    }

    /// The least evidence that makes a difference to any passage.
    fn lowest_evidence(&self) -> f64 {
        self.min_evidence
            .min(self.tuning.ask_gate)
            .min(self.short.unwrap_or(f64::INFINITY))
    }

    fn lets_through(
        &self,
        connection: &Connection,
        found: &Found,
        evidence: Option<Evidence>,
    ) -> Result<bool> {
        let has_words = match evidence {
            Some(Evidence { share, terms }) if terms >= self.min_terms => {
                share >= self.min_evidence
                    || self.short.is_some_and(|short| share >= short)
                        && terms > 1
                        && self.is_short(connection, found)?
            }
            _ => false,
        };
        let is_similar = found
            .scores
            .similarity
            .zip(self.min_similarity)
            .is_some_and(|(similarity, min)| similarity >= min);
        let from_graph = found.channels.contains(&Channel::Graph)
            && (matches!(found.item, Item::Entity(_))
                || self.mode == Mode::Ask
                || evidence.is_some_and(|evidence| evidence.share >= self.tuning.ask_gate));
        Ok(has_words || is_similar || from_graph)
    }

    fn is_short(&self, connection: &Connection, found: &Found) -> Result<bool> {
        let Item::Passage(passage) = &found.item else {
            return Ok(false);
        };
        Ok(lexical::words(connection, passage.id)? <= self.tuning.short_passage)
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
        Channel::Dates => weights.dates,
        Channel::Neighbours => weights.neighbours,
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

/// A preference for what is from the days the query names, or from the weeks after them.
fn add_dates(found: &mut [Found], fusion: &Fusion, days: &RangeInclusive<i64>) {
    let full = contribution(fusion, Channel::Dates, 1, 1.0);
    for found in found {
        let day = day_of(found.item.time());
        if day >= *days.start() {
            let later = (day - days.end()).max(0) as f64;
            found.scores.fused += full * (-later / DAYS_TO_TELL).exp();
        }
    }
}

/// Lets the caller's model order the first `depth` passages.
fn rerank(
    connection: &Connection,
    found: &mut [Found],
    query: &str,
    reranker: &dyn Reranker,
    depth: usize,
) -> Result<()> {
    let is_passage = |found: &&mut Found| matches!(found.item, Item::Passage(_));
    let mut best: Vec<&mut Found> = found.iter_mut().filter(is_passage).take(depth).collect();
    let mut texts = Vec::new();
    for found in &best {
        if let Item::Passage(candidate) = &found.item {
            texts.push(vectors::with_context(
                candidate.author.as_deref(),
                candidate.title.as_deref(),
                &candidate.heading,
                &candidate.text(connection)?,
            ));
        }
    }
    if texts.is_empty() {
        return Ok(());
    }
    let scores = reranker.score(query, &texts).map_err(Error::Model)?;
    check_count("scores", scores.len(), texts.len())?;
    if scores.iter().any(|score| score.is_nan()) {
        return Err(Error::Model("a score is not a number".into()));
    }
    for (found, score) in best.iter_mut().zip(scores) {
        found.scores.reranked = Some(score);
    }
    // Stable, and those without a score come after all others.
    found.sort_by(|a, b| match (a.scores.reranked, b.scores.reranked) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    Ok(())
}

/// The most recently updated sources that are not among the hits yet.
fn recent(
    connection: &Connection,
    candidates: &mut Candidates<'_>,
    query: &Query,
    shown: &[String],
) -> Result<Vec<Found>> {
    if query.recent == 0 {
        return Ok(Vec::new());
    }
    let sources = sources::list(
        connection,
        &query.filter,
        query.recent.saturating_add(shown.len()),
    )?;
    let mut recent = Vec::new();
    for source in sources {
        if recent.len() == query.recent {
            break;
        }
        if shown.contains(&source.id) {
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
            recent.push(Found {
                item: Item::Passage(candidate),
                channels: vec![Channel::Recency],
                scores: Scores::default(),
            });
        }
    }
    Ok(recent)
}

fn reference(item: &Item) -> Reference {
    match item {
        Item::Passage(candidate) => candidate.reference(),
        Item::Entity(card) => Reference::Entity {
            id: card.entity.id.clone(),
        },
    }
}
