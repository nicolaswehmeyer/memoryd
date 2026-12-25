//! From an ordered list of finds to hits: at most a few per source, neighbours together, within the budget.

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::Value;

use super::candidates::Candidate;
use super::{Found, Hit, Item, Query, Volume};
use crate::passage::{char_count, cut_at_sentence, cut_at_word};
use crate::{ItemKind, Reference, Result, SourceKind};

/// Between pieces of a turn that do not touch.
const GAP: &str = "\n[…]\n";

/// Finds that become one hit.
struct Group {
    best: Found,
    /// The passages of the hit in their original order, with their texts. Empty for an entity.
    passages: Vec<(Rc<Candidate>, String)>,
    text: String,
    chars: usize,
    truncated: bool,
}

impl Group {
    /// Whether the passage continues this hit: another piece of the same turn, or the passage before or after in the
    /// same document. Neighbouring turns stay apart, because they have different authors.
    fn belongs(&self, store: usize, candidate: &Candidate) -> bool {
        store == self.best.store
            && self.passages.iter().any(|(member, _)| {
                member.source_id == candidate.source_id
                    && match candidate.kind {
                        SourceKind::Conversation => member.n == candidate.n,
                        SourceKind::Document => member.position.abs_diff(candidate.position) == 1,
                    }
            })
    }

    fn into_hit(self, volume: &Volume<'_>, query: &Query) -> Result<Hit> {
        let best = reference(&self.best.item);
        let references = self
            .passages
            .iter()
            .map(|(candidate, _)| candidate.reference());
        let merged: Vec<Reference> = references.filter(|reference| *reference != best).collect();
        let Found {
            item,
            channels,
            phrasing,
            scores,
            store: _,
        } = self.best;
        let hit = Hit {
            reference: best,
            merged,
            kind: ItemKind::Entity,
            source: None,
            title: None,
            heading: None,
            collection: None,
            store: volume.name.map(str::to_owned),
            time: Some(item.time()),
            role: None,
            author: None,
            key: None,
            source_metadata: Value::Null,
            turn_metadata: Value::Null,
            text: self.text,
            truncated: self.truncated,
            channels,
            phrasing: (!query.phrasings.is_empty()).then_some(phrasing),
            scores,
        };
        Ok(match item {
            Item::Entity(card) => Hit {
                title: Some(card.entity.name),
                ..hit
            },
            Item::Passage(candidate) => {
                let (source_metadata, turn_metadata) = if query.metadata {
                    candidate.metadata(volume.connection)?
                } else {
                    Default::default()
                };
                Hit {
                    kind: candidate.item_kind(),
                    source: Some(candidate.source.clone()),
                    title: candidate.title.clone(),
                    heading: Some(candidate.heading.clone()).filter(|heading| !heading.is_empty()),
                    collection: candidate.collection.clone(),
                    role: candidate.role.clone(),
                    author: candidate.author.clone(),
                    key: candidate.key.clone(),
                    source_metadata,
                    turn_metadata,
                    ..hit
                }
            }
        })
    }
}

/// The text of passages in their original order.
fn join(passages: &[(Rc<Candidate>, String)]) -> String {
    let mut joined = String::new();
    let mut previous: Option<i64> = None;
    for (candidate, text) in passages {
        if previous.is_some_and(|position| position + 1 != candidate.position) {
            joined.truncate(joined.trim_end().len());
            joined.push_str(GAP);
        }
        previous = Some(candidate.position);
        joined += text;
    }
    joined.trim().to_owned()
}

/// Turns finds into hits, best first, until the budget is used up.
pub(super) struct Packer<'a> {
    volumes: &'a [Volume<'a>],
    remaining: usize,
    full: bool,
    groups: Vec<Group>,
}

impl<'a> Packer<'a> {
    pub(super) fn new(volumes: &'a [Volume<'a>], budget: usize) -> Self {
        Self {
            volumes,
            remaining: budget,
            full: budget == 0,
            groups: Vec::new(),
        }
    }

    /// The sources among the hits, each with its store.
    pub(super) fn sources(&self) -> Vec<(usize, String)> {
        let found = self.groups.iter().map(|group| &group.best);
        found
            .filter_map(|found| Some((found.store, found.source()?.to_owned())))
            .collect()
    }

    /// The hits, with what the query asks to be told about them.
    pub(super) fn finish(self, query: &Query) -> Result<Vec<Hit>> {
        let groups = self.groups.into_iter();
        groups
            .map(|group| {
                let volume = &self.volumes[group.best.store];
                group.into_hit(volume, query)
            })
            .collect()
    }

    /// Takes finds in order until there are `limit` hits. The budget is spent in the same order: a passage that continues
    /// an earlier hit joins it in its turn, and not before better finds have their place.
    pub(super) fn fill(
        &mut self,
        found: Vec<Found>,
        limit: usize,
        per_source: usize,
    ) -> Result<()> {
        let mut taken: HashMap<(usize, i64), usize> = HashMap::new();
        for found in found {
            if self.full {
                break;
            }
            if let Item::Passage(candidate) = &found.item {
                let taken = taken.entry((found.store, candidate.source_id)).or_default();
                if *taken == per_source {
                    continue;
                }
                *taken += 1;
                if let Some(group) = self
                    .groups
                    .iter()
                    .position(|group| group.belongs(found.store, candidate))
                {
                    self.extend(group, candidate)?;
                    continue;
                }
            }
            if self.groups.len() == limit {
                break;
            }
            self.push(found)?;
        }
        Ok(())
    }

    /// Adds a passage to a hit, unless the hit then does not fit any more.
    fn extend(&mut self, group: usize, candidate: &Rc<Candidate>) -> Result<()> {
        let group = &mut self.groups[group];
        let text = candidate.text(self.volumes[group.best.store].connection)?;
        let place = group
            .passages
            .partition_point(|(member, _)| member.position < candidate.position);
        group.passages.insert(place, (Rc::clone(candidate), text));
        let text = join(&group.passages);
        let chars = char_count(&text);
        let more = chars.saturating_sub(group.chars);
        if more > self.remaining {
            group.passages.remove(place);
            return Ok(());
        }
        self.remaining -= more;
        group.text = text;
        group.chars = chars;
        Ok(())
    }

    pub(super) fn push(&mut self, found: Found) -> Result<()> {
        if self.full {
            return Ok(());
        }
        let passages = match &found.item {
            Item::Passage(candidate) => {
                vec![(
                    Rc::clone(candidate),
                    candidate.text(self.volumes[found.store].connection)?,
                )]
            }
            Item::Entity(_) => Vec::new(),
        };
        let mut text = match &found.item {
            Item::Passage(_) => join(&passages),
            Item::Entity(card) => card.text.clone(),
        };
        let mut chars = char_count(&text);
        let truncated = chars > self.remaining;
        if truncated {
            // This is the last hit. When not even a sentence of it fits it is left out, unless it is the only one.
            self.full = true;
            let cut = match cut_at_sentence(&text, self.remaining) {
                Some(cut) => cut,
                None if self.groups.is_empty() => cut_at_word(&text, self.remaining),
                None => return Ok(()),
            };
            text = cut.to_owned();
            chars = char_count(&text);
        }
        self.remaining -= chars;
        self.full |= self.remaining == 0;
        self.groups.push(Group {
            best: found,
            passages,
            text,
            chars,
            truncated,
        });
        Ok(())
    }
}

fn reference(item: &Item) -> Reference {
    match item {
        Item::Passage(candidate) => candidate.reference(),
        Item::Entity(card) => Reference::Entity {
            id: card.entity.id.clone(),
        },
    }
}
