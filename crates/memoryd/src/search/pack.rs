//! From an ordered list of finds to hits: at most a few per source, neighbours together, within the budget.

use std::collections::HashMap;
use std::rc::Rc;

use rusqlite::Connection;

use super::candidates::Candidate;
use super::{Found, Hit, Item, reference};
use crate::passage::{char_count, cut_at_sentence, cut_at_word};
use crate::{ItemKind, Reference, Result, SourceKind};

/// Between pieces of a turn that do not touch.
const GAP: &str = "\n[…]\n";

/// Finds that become one hit. The first one is the best.
pub(super) struct Group {
    best: Found,
    more: Vec<Rc<Candidate>>,
}

impl Group {
    pub(super) fn single(found: Found) -> Self {
        Self {
            best: found,
            more: Vec::new(),
        }
    }

    fn passages(&self) -> impl Iterator<Item = &Rc<Candidate>> {
        let best = match &self.best.item {
            Item::Passage(candidate) => Some(candidate),
            Item::Entity(_) => None,
        };
        best.into_iter().chain(&self.more)
    }

    /// Whether the passage continues this hit: another piece of the same turn, or the passage before or after in the
    /// same document. Neighbouring turns stay apart, because they have different authors.
    fn belongs(&self, candidate: &Candidate) -> bool {
        self.passages().any(|member| {
            member.source_id == candidate.source_id
                && match candidate.kind {
                    SourceKind::Conversation => member.n == candidate.n,
                    SourceKind::Document => member.position.abs_diff(candidate.position) == 1,
                }
        })
    }
}

/// Takes finds in order until there are `limit` groups.
pub(super) fn group(found: Vec<Found>, limit: usize, per_source: usize) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut taken: HashMap<i64, usize> = HashMap::new();
    for found in found {
        if let Item::Passage(candidate) = &found.item {
            let taken = taken.entry(candidate.source_id).or_default();
            if *taken == per_source {
                continue;
            }
            if let Some(group) = groups.iter_mut().find(|group| group.belongs(candidate)) {
                *taken += 1;
                group.more.push(Rc::clone(candidate));
                continue;
            }
            if groups.len() < limit {
                *taken += 1;
            }
        }
        if groups.len() == limit {
            break;
        }
        groups.push(Group::single(found));
    }
    groups
}

/// Turns groups into hits until the budget is used up.
pub(super) struct Packer<'a> {
    connection: &'a Connection,
    remaining: usize,
    full: bool,
    hits: Vec<Hit>,
}

impl<'a> Packer<'a> {
    pub(super) fn new(connection: &'a Connection, budget: usize) -> Self {
        Self {
            connection,
            remaining: budget,
            full: budget == 0,
            hits: Vec::new(),
        }
    }

    pub(super) fn hits(&self) -> &[Hit] {
        &self.hits
    }

    pub(super) fn finish(self) -> Vec<Hit> {
        self.hits
    }

    pub(super) fn push(&mut self, mut group: Group) -> Result<()> {
        if self.full {
            return Ok(());
        }
        self.drop_neighbours(&mut group)?;
        let mut hit = self.build(group)?;
        let length = char_count(&hit.text);
        if length > self.remaining {
            // This is the last hit. When not even a sentence of it fits it is left out, unless it is the only one.
            self.full = true;
            let cut = match cut_at_sentence(&hit.text, self.remaining) {
                Some(cut) => cut,
                None if self.hits.is_empty() => cut_at_word(&hit.text, self.remaining),
                None => return Ok(()),
            };
            hit.text = cut.to_owned();
            hit.truncated = true;
        }
        self.remaining = self.remaining.saturating_sub(length);
        self.full |= self.remaining == 0;
        self.hits.push(hit);
        Ok(())
    }

    /// Leaves out merged passages until the rest fits, the weakest first. The best one stays, and only when it does not
    /// fit alone its text is cut. Cutting the merged text could remove the best passage and keep a neighbour.
    fn drop_neighbours(&self, group: &mut Group) -> Result<()> {
        let best = reference(&group.best.item);
        while !group.more.is_empty() && char_count(&self.text(group, &best)?.0) > self.remaining {
            group.more.pop();
        }
        Ok(())
    }

    fn build(&self, group: Group) -> Result<Hit> {
        let best = reference(&group.best.item);
        let (text, merged) = self.text(&group, &best)?;
        let Found {
            item,
            channels,
            scores,
        } = group.best;
        Ok(match item {
            Item::Entity(card) => Hit {
                reference: best,
                merged,
                kind: ItemKind::Entity,
                source: None,
                title: Some(card.entity.name),
                heading: None,
                collection: None,
                time: Some(card.time),
                role: None,
                author: None,
                text: card.text,
                truncated: false,
                channels,
                scores,
            },
            Item::Passage(candidate) => Hit {
                reference: best,
                merged,
                kind: candidate.item_kind(),
                source: Some(candidate.source.clone()),
                title: candidate.title.clone(),
                heading: Some(candidate.heading.clone()).filter(|heading| !heading.is_empty()),
                collection: candidate.collection.clone(),
                time: Some(candidate.time),
                role: candidate.role.clone(),
                author: candidate.author.clone(),
                text,
                truncated: false,
                channels,
                scores,
            },
        })
    }

    /// The text of the passages in their original order and the references besides the best.
    fn text(&self, group: &Group, best: &Reference) -> Result<(String, Vec<Reference>)> {
        let mut passages: Vec<_> = group.passages().collect();
        passages.sort_by_key(|candidate| candidate.position);
        let mut statement = self
            .connection
            .prepare_cached("SELECT text FROM passages WHERE id = ?1")?;
        let mut text = String::new();
        let mut merged = Vec::new();
        let mut previous: Option<i64> = None;
        for candidate in passages {
            if previous.is_some_and(|position| position + 1 != candidate.position) {
                text.truncate(text.trim_end().len());
                text.push_str(GAP);
            }
            previous = Some(candidate.position);
            text += &statement.query_row([candidate.id], |row| row.get::<_, String>(0))?;
            let reference = candidate.reference();
            if reference != *best {
                merged.push(reference);
            }
        }
        Ok((text.trim().to_owned(), merged))
    }
}
