//! Runs the channels, fuses their rankings and decides what is good enough to return.
//!
//! A search reads one store or several. Stores are ranked in groups: those of one group as if they were one store, and
//! the groups apart from each other, see [`Statistics`].

mod candidates;
mod confidence;
mod entities;
mod fusion;
mod gate;
mod lexical;
mod neighbours;
mod pack;
mod phrasings;
mod rank;
mod recent;
mod rerank;
mod speaker;
mod typeahead;
mod types;

pub use types::{Channel, ChannelWeights, Channels, Fusion, Hit, Mode, Phrasing, Query, Scores};

pub(crate) use candidates::{Scored, take_best};

use rusqlite::Connection;

use crate::db::{languages, meta};
use crate::federation::Statistics;
use crate::sources::Scope;
use crate::text::Tongues;
use crate::vectors::VectorCache;
use crate::{Error, Reranker, Result, Timestamp, Tuning};

use candidates::{Candidate, Candidates};
use entities::EntityCard;
use pack::Packer;

/// A store to search, with one snapshot of its content.
pub(crate) struct Volume<'a> {
    /// What the caller calls it, when there are several.
    pub(crate) name: Option<&'a str>,
    pub(crate) connection: &'a Connection,
    pub(crate) tuning: &'a Tuning,
    pub(crate) cache: &'a VectorCache,
}

/// A store in the course of a search.
struct Reading<'a> {
    /// Its place among those of the search.
    index: usize,
    connection: &'a Connection,
    tuning: &'a Tuning,
    cache: &'a VectorCache,
    /// How any of its passages is written.
    present: Tongues,
    /// What the filter lets through.
    candidates: Candidates<'a>,
}

/// Something that can become a hit.
enum Item {
    Passage(std::rc::Rc<Candidate>),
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
    /// The [`Reading::index`] of its store.
    store: usize,
    item: Item,
    channels: Vec<Channel>,
    /// Its place among the phrasings of the question.
    phrasing: usize,
    scores: Scores,
}

impl Found {
    fn new(store: usize, item: Item) -> Self {
        Self {
            store,
            item,
            channels: Vec::new(),
            phrasing: 0,
            scores: Scores::default(),
        }
    }

    /// The id of the source of a passage.
    fn source(&self) -> Option<&str> {
        match &self.item {
            Item::Passage(candidate) => Some(&candidate.source),
            Item::Entity(_) => None,
        }
    }
}

/// Searches the stores and merges what they have into one list.
pub(crate) fn search(
    volumes: &[Volume<'_>],
    statistics: Statistics,
    query: &Query,
    reranker: Option<(&dyn Reranker, usize)>,
) -> Result<Vec<Hit>> {
    query.validate()?;
    if volumes.is_empty() {
        return Ok(Vec::new());
    }
    let mut readings = Vec::with_capacity(volumes.len());
    for (index, volume) in volumes.iter().enumerate() {
        let scope = Scope::resolve(volume.connection, &query.filter)?;
        readings.push(Reading {
            index,
            connection: volume.connection,
            tuning: volume.tuning,
            cache: volume.cache,
            present: languages::present(volume.connection)?,
            candidates: Candidates::new(volume.connection, scope),
        });
    }
    let is_typed = query.mode == Mode::Typeahead;
    let has_vector = query.asked().any(|asked| asked.vector.is_some());
    if has_vector && query.channels.dense && !is_typed {
        check_models(volumes)?;
    }
    let mut found = match statistics {
        _ if is_typed => {
            let mut found = Vec::new();
            for reading in &mut readings {
                found.append(&mut typeahead::find(
                    reading,
                    query,
                    volumes[reading.index].name,
                )?);
            }
            // Stable, like the order by score that follows.
            found.sort_by_key(|found| std::cmp::Reverse(found.item.time()));
            found
        }
        _ => {
            let together = match statistics {
                Statistics::Shared => readings.len(),
                Statistics::Separate => 1,
            };
            let mut groups = Vec::new();
            for (phrasing, asked) in query.asked().enumerate() {
                for readings in readings.chunks_mut(together) {
                    groups.push(rank::rank(readings, query, asked, phrasing)?);
                }
            }
            let found = rank::merge(groups, &query.fusion);
            if query.phrasings.is_empty() {
                found
            } else {
                phrasings::once_each(found)
            }
        }
    };
    rank::in_order(&mut found);
    if let Some((reranker, depth)) = reranker {
        rerank::rerank(&readings, &mut found, query, reranker, depth)?;
    }
    found.sort_by_key(|found| found.item.place());

    let mut packer = Packer::new(volumes, query.budget.unwrap_or(usize::MAX));
    packer.fill(found, query.most_hits(), query.per_source)?;
    for found in recent::recent(&mut readings, query, packer.sources())? {
        packer.push(found)?;
    }
    packer.finish(query)
}

/// One vector can only be compared with those of its model.
fn check_models(volumes: &[Volume<'_>]) -> Result<()> {
    let mut known: Option<String> = None;
    for volume in volumes {
        let model = meta::get(volume.connection, meta::VECTOR_MODEL)?;
        match (&known, model) {
            (Some(known), Some(model)) if *known != model => {
                return Err(Error::ModelMismatch {
                    stored: model,
                    given: known.clone(),
                });
            }
            (None, model) => known = model,
            _ => {}
        }
    }
    Ok(())
}
