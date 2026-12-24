//! Writing the turns of a conversation: which of them are stored already, which changed, and which are new.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::db::index::{self, NewPassage, Removed};
use crate::error::Missing;
use crate::item::{TURN_COLUMNS, stored_turn};
use crate::model::check_key;
use crate::passage::{self, Passage};
use crate::redact::{Redaction, RedactionPass};
use crate::sources::{self, NewSource, SourceRow, item_text, meta_text, timestamp};
use crate::{
    Conversation, Error, PassageSizes, Result, SourceKind, Stored, StoredTurn, Timestamp, Turn,
    graph, vectors,
};

/// What makes two turns at the same time the same turn.
type Content<'a> = (Timestamp, &'a str, Option<&'a str>, Cow<'a, str>);

/// Turns that were checked and redacted, which needs no transaction.
pub(crate) struct CheckedTurns<'a> {
    conversation: &'a Conversation,
    turns: &'a [Turn],
    title: Option<Cow<'a, str>>,
    /// The outer `None` leaves what is stored, the inner one removes it.
    meta: Option<Option<String>>,
    texts: Vec<Cow<'a, str>>,
    /// The metadata of each turn.
    metadata: Vec<Option<String>>,
    redacted: usize,
}

impl<'a> CheckedTurns<'a> {
    pub(crate) fn new(
        redaction: &Redaction,
        conversation: &'a Conversation,
        turns: &'a [Turn],
    ) -> Result<Self> {
        check_key("conversation.id", &conversation.id)?;
        if let Some(collection) = &conversation.collection {
            check_key("conversation.collection", collection)?;
        }
        let mut keys = HashSet::new();
        for turn in turns {
            check_key("turn.role", &turn.role)?;
            if let Some(author) = &turn.author {
                check_key("turn.author", author)?;
            }
            if let Some(key) = &turn.key {
                check_key("turn.key", key)?;
                if !keys.insert(key) {
                    return Err(Error::invalid(
                        "turn.key",
                        format!("{key:?} is given to two turns"),
                    ));
                }
            }
        }
        let mut redaction = RedactionPass::new(redaction);
        let title = redaction.optional(conversation.title.as_deref())?;
        sources::check_optional_text("conversation.title", title.as_deref())?;
        let meta = match &conversation.metadata {
            Some(meta) => Some(meta_text("conversation.metadata", &redaction.json(meta)?)?),
            None => None,
        };
        let mut texts = Vec::with_capacity(turns.len());
        let mut metadata = Vec::with_capacity(turns.len());
        for turn in turns {
            metadata.push(meta_text(
                "turn.metadata",
                &redaction.json(&turn.metadata)?,
            )?);
            let text = redaction.text(&turn.text)?;
            sources::check_optional_text("turn.text", Some(&text))?;
            texts.push(text);
        }
        Ok(Self {
            conversation,
            turns,
            title,
            meta,
            texts,
            metadata,
            redacted: redaction.changed,
        })
    }

    /// The passages of every turn.
    pub(crate) fn passages(&self, sizes: &PassageSizes) -> Vec<Vec<Passage<'_>>> {
        let texts = self.texts.iter();
        texts.map(|text| passage::split(text, sizes)).collect()
    }
}

/// What happens to the turns that are stored and not given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Others {
    Stay,
    Go,
}

/// What a given turn is to the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// Stored like this.
    Known(u32),
    /// Stored under the same key with another content.
    Changed(u32),
    New,
}

struct Plan {
    /// For every given turn.
    places: Vec<Place>,
    /// The numbers of the turns to remove.
    gone: Vec<u32>,
}

pub(crate) fn put_turns(
    connection: &Connection,
    checked: &CheckedTurns<'_>,
    passages: &[Vec<Passage<'_>>],
    others: Others,
) -> Result<Stored> {
    let CheckedTurns {
        conversation,
        turns,
        title,
        meta,
        ..
    } = checked;
    let now = Timestamp::now();
    let existing = sources::find_of_kind(connection, &conversation.id, SourceKind::Conversation)?;
    let created = existing.is_none();
    let (source_id, next_n) = match &existing {
        Some(row) => {
            if let Some(title) = title
                && row.title.as_deref() != Some(title)
            {
                index::set_title(connection, row.id, Some(title))?;
            }
            (row.id, row.next_n)
        }
        None => {
            let first_n = sources::first_n(connection)?;
            let source = NewSource {
                kind: SourceKind::Conversation,
                name: &conversation.id,
                title: title.as_deref(),
                collection: conversation.collection.as_deref(),
                created: now,
                updated: now,
                meta: meta.as_ref().and_then(Option::as_deref),
                next_n: first_n,
            };
            (sources::insert(connection, &source)?, first_n)
        }
    };

    let plan = match others {
        _ if created => Plan {
            places: vec![Place::New; turns.len()],
            gone: Vec::new(),
        },
        Others::Stay => plan_growth(connection, source_id, checked)?,
        Others::Go => plan_replacement(connection, source_id, checked)?,
    };
    let mut writer = Writer {
        connection,
        source_id,
        next_n,
        position: connection
            .prepare_cached(
                "SELECT coalesce(max(position) + 1, 0) FROM passages WHERE source_id = ?1",
            )?
            .query_row([source_id], |row| row.get(0))?,
    };
    let mut stored = Stored {
        source: conversation.id.clone(),
        created,
        references: Vec::with_capacity(turns.len()),
        added: 0,
        changed: 0,
        unchanged: 0,
        removed: plan.gone.len(),
        observations_removed: 0,
        metadata_changed: false,
        redacted: checked.redacted,
    };
    // First, so that a key is free for the turn that has it now.
    for n in &plan.gone {
        stored.observations_removed += remove(connection, source_id, *n)?.observations;
    }
    let contents = checked.texts.iter().zip(&checked.metadata).zip(passages);
    for ((turn, place), ((text, metadata), passages)) in
        turns.iter().zip(&plan.places).zip(contents)
    {
        let metadata = metadata.as_deref();
        let n = match *place {
            Place::Known(n) => {
                stored.unchanged += 1;
                stored.metadata_changed |= writer.keep(n, turn, metadata)?;
                n
            }
            Place::Changed(n) => {
                stored.changed += 1;
                stored.observations_removed += writer.rewrite(n, turn, text, metadata, passages)?;
                n
            }
            Place::New => {
                stored.added += 1;
                writer.add(turn, turn.time.unwrap_or(now), metadata, passages)?
            }
        };
        let reference = SourceKind::Conversation.item(&conversation.id, n);
        stored.references.push(reference);
    }
    vectors::forget_model_if_unused(connection)?;

    let next_n = writer.next_n;
    if let Some(row) = &existing {
        stored.metadata_changed |= is_relabelled(row, checked);
    }
    connection
        .prepare_cached(
            "UPDATE sources SET next_n = ?2, collection = coalesce(?3, collection), \
             metadata = CASE WHEN ?4 THEN ?5 ELSE metadata END WHERE id = ?1",
        )?
        .execute(params![
            source_id,
            next_n,
            conversation.collection,
            meta.is_some(),
            meta.as_ref().and_then(Option::as_deref),
        ])?;
    if stored.added + stored.changed + stored.removed > 0 {
        update_times(connection, source_id)?;
    }
    Ok(stored)
}

fn is_relabelled(row: &SourceRow, checked: &CheckedTurns<'_>) -> bool {
    let CheckedTurns {
        conversation,
        title,
        meta,
        ..
    } = checked;
    title.is_some() && row.title.as_deref() != title.as_deref()
        || conversation.collection.is_some() && row.collection != conversation.collection
        || meta.as_ref().is_some_and(|meta| row.meta != *meta)
}

/// Brings the times of a conversation in line with its turns. One without turns keeps its times.
fn update_times(connection: &Connection, source_id: i64) -> Result<()> {
    connection
        .prepare_cached(
            "UPDATE sources SET \
             created = coalesce((SELECT min(time) FROM turns WHERE source_id = ?1), created), \
             updated = coalesce((SELECT max(time) FROM turns WHERE source_id = ?1), updated) \
             WHERE id = ?1",
        )?
        .execute([source_id])?;
    Ok(())
}

/// The columns of a turn that say whether it is the one given.
struct Known {
    n: u32,
    key: Option<String>,
    role: String,
    author: Option<String>,
    time: Timestamp,
}

const KNOWN_COLUMNS: &str = "n, key, role, author, time";

impl Known {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            n: row.get(0)?,
            key: row.get(1)?,
            role: row.get(2)?,
            author: row.get(3)?,
            time: timestamp(row, 4)?,
        })
    }

    /// Whether it says the same. A turn given without a time leaves the stored one.
    fn says(
        &self,
        connection: &Connection,
        source_id: i64,
        turn: &Turn,
        text: &str,
    ) -> Result<bool> {
        Ok(turn.time.is_none_or(|time| time == self.time)
            && turn.role == self.role
            && turn.author == self.author
            && item_text(connection, source_id, self.n)? == text)
    }
}

/// Recognises turns by their key, and those with a time of their own by time and content. Without either, `ok` said
/// twice is two turns.
fn plan_growth(
    connection: &Connection,
    source_id: i64,
    checked: &CheckedTurns<'_>,
) -> Result<Plan> {
    let mut by_content = turns_at_the_same_times(connection, source_id, checked.turns)?;
    let mut places = Vec::with_capacity(checked.turns.len());
    for (turn, text) in checked.turns.iter().zip(&checked.texts) {
        if let Some(key) = &turn.key
            && let Some(known) = with_key(connection, source_id, key)?
        {
            places.push(if known.says(connection, source_id, turn, text)? {
                Place::Known(known.n)
            } else {
                Place::Changed(known.n)
            });
            continue;
        }
        let known = turn.time.and_then(|time| {
            let content: Content<'_> = (time, &turn.role, turn.author.as_deref(), text.clone());
            let known = by_content.get_mut(&content)?;
            // A turn that has another key is another turn. One without a key gets the one given now.
            let is_same = |(_, has_key): &(u32, bool)| turn.key.is_none() || !has_key;
            known.remove(known.iter().position(is_same)?)
        });
        places.push(known.map_or(Place::New, |(n, _)| Place::Known(n)));
    }
    Ok(Plan {
        places,
        gone: Vec::new(),
    })
}

/// Follows the stored turns with the given ones. Numbers say what comes after what, so a turn behind a new one cannot
/// keep its number.
fn plan_replacement(
    connection: &Connection,
    source_id: i64,
    checked: &CheckedTurns<'_>,
) -> Result<Plan> {
    let mut stored: VecDeque<Known> = connection
        .prepare_cached(&format!(
            "SELECT {KNOWN_COLUMNS} FROM turns WHERE source_id = ?1 ORDER BY n"
        ))?
        .query_map([source_id], Known::read)?
        .collect::<rusqlite::Result<_>>()?;
    let keys: HashSet<&str> = checked
        .turns
        .iter()
        .filter_map(|turn| turn.key.as_deref())
        .collect();
    let mut plan = Plan {
        places: Vec::with_capacity(checked.turns.len()),
        gone: Vec::new(),
    };
    for (turn, text) in checked.turns.iter().zip(&checked.texts) {
        let mut place = Place::New;
        for (index, known) in stored.iter().enumerate() {
            let same_key = known.key.is_some() && known.key == turn.key;
            // One that is given under its own key is not taken for another turn with the same words.
            let is_taken = known.key.as_deref().is_some_and(|key| keys.contains(key));
            if !same_key && (is_taken || known.key.is_some() && turn.key.is_some()) {
                continue;
            }
            if known.says(connection, source_id, turn, text)? {
                place = Place::Known(known.n);
            } else if same_key {
                place = Place::Changed(known.n);
            } else {
                continue;
            }
            plan.gone
                .extend(stored.drain(..=index).take(index).map(|known| known.n));
            break;
        }
        if place == Place::New {
            plan.gone.extend(stored.drain(..).map(|known| known.n));
        }
        plan.places.push(place);
    }
    plan.gone.extend(stored.into_iter().map(|known| known.n));
    Ok(plan)
}

fn with_key(connection: &Connection, source_id: i64, key: &str) -> Result<Option<Known>> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {KNOWN_COLUMNS} FROM turns WHERE source_id = ?1 AND key = ?2"
        ))?
        .query_row(params![source_id, key], Known::read)
        .optional()?)
}

/// The stored turns that share a time with one of `turns`: their numbers in order, and whether they have a key.
fn turns_at_the_same_times<'a>(
    connection: &Connection,
    source_id: i64,
    turns: &'a [Turn],
) -> Result<HashMap<Content<'a>, VecDeque<(u32, bool)>>> {
    let mut by_time: HashMap<Timestamp, Vec<&Turn>> = HashMap::new();
    for turn in turns {
        if let Some(time) = turn.time {
            by_time.entry(time).or_default().push(turn);
        }
    }
    let mut stored: HashMap<Content<'a>, VecDeque<(u32, bool)>> = HashMap::new();
    // Without the hint SQLite prefers the primary key, which has the right order but reads the whole conversation for
    // every time.
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {KNOWN_COLUMNS} FROM turns INDEXED BY turns_by_time \
         WHERE source_id = ?1 AND time = ?2 ORDER BY n"
    ))?;
    for (time, candidates) in by_time {
        for known in statement.query_map(params![source_id, time.as_millis()], Known::read)? {
            let known = known?;
            // Borrowing role and author from the caller's turn keeps the key cheap to look up.
            let Some(turn) = candidates
                .iter()
                .find(|turn| turn.role == known.role && turn.author == known.author)
            else {
                continue;
            };
            let text = item_text(connection, source_id, known.n)?;
            stored
                .entry((time, &turn.role, turn.author.as_deref(), Cow::Owned(text)))
                .or_default()
                .push_back((known.n, known.key.is_some()));
        }
    }
    Ok(stored)
}

struct Writer<'a> {
    connection: &'a Connection,
    source_id: i64,
    next_n: u32,
    position: i64,
}

impl Writer<'_> {
    /// Returns whether the metadata changed.
    fn keep(&self, n: u32, turn: &Turn, metadata: Option<&str>) -> Result<bool> {
        if let Some(key) = &turn.key {
            self.connection
                .prepare_cached(
                    "UPDATE turns SET key = ?3 WHERE source_id = ?1 AND n = ?2 AND key IS NULL",
                )?
                .execute(params![self.source_id, n, key])?;
        }
        if metadata.is_none() {
            return Ok(false);
        }
        let changed = self
            .connection
            .prepare_cached(
                "UPDATE turns SET metadata = ?3 \
                 WHERE source_id = ?1 AND n = ?2 AND metadata IS NOT ?3",
            )?
            .execute(params![self.source_id, n, metadata])?;
        Ok(changed > 0)
    }

    fn add(
        &mut self,
        turn: &Turn,
        time: Timestamp,
        metadata: Option<&str>,
        passages: &[Passage<'_>],
    ) -> Result<u32> {
        let n = sources::next_number(&mut self.next_n)?;
        insert_turn(self.connection, self.source_id, n, turn, time, metadata)?;
        self.insert_pieces(n, passages)?;
        Ok(n)
    }

    /// Gives a turn another content under the same number. Returns how many observations went with the old text.
    fn rewrite(
        &mut self,
        n: u32,
        turn: &Turn,
        text: &str,
        metadata: Option<&str>,
        passages: &[Passage<'_>],
    ) -> Result<usize> {
        let mut observations = 0;
        if item_text(self.connection, self.source_id, n)? == text {
            // Only who said it or when has changed, which is part of the index entries but not of the text.
            index::replace_entries(self.connection, self.source_id, n..=n, || {
                self.describe(n, turn, metadata)
            })?;
            // The author is part of what is embedded.
            vectors::ask_again(self.connection, self.source_id, n..=n)?;
        } else {
            let facts = graph::remove_observations(self.connection, self.source_id, Some(n))?;
            observations = facts.observations;
            remove_pieces(self.connection, self.source_id, n)?;
            self.describe(n, turn, metadata)?;
            self.insert_pieces(n, passages)?;
        }
        Ok(observations)
    }

    fn describe(&self, n: u32, turn: &Turn, metadata: Option<&str>) -> Result<()> {
        self.connection
            .prepare_cached(
                "UPDATE turns SET role = ?3, author = ?4, time = coalesce(?5, time), \
                 metadata = coalesce(?6, metadata) WHERE source_id = ?1 AND n = ?2",
            )?
            .execute(params![
                self.source_id,
                n,
                turn.role,
                turn.author,
                turn.time.map(Timestamp::as_millis),
                metadata
            ])?;
        Ok(())
    }

    fn insert_pieces(&mut self, n: u32, passages: &[Passage<'_>]) -> Result<()> {
        for (part, passage) in (0..).zip(passages) {
            index::insert(
                self.connection,
                &NewPassage {
                    source_id: self.source_id,
                    position: self.position,
                    n,
                    part,
                    heading: &passage.heading,
                    text: passage.text,
                },
            )?;
            self.position += 1;
        }
        Ok(())
    }
}

pub(crate) fn insert_turn(
    connection: &Connection,
    source_id: i64,
    n: u32,
    turn: &Turn,
    time: Timestamp,
    metadata: Option<&str>,
) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO turns (source_id, n, role, author, time, metadata, key) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?
        .execute(params![
            source_id,
            n,
            turn.role,
            turn.author,
            time.as_millis(),
            metadata,
            turn.key
        ])?;
    Ok(())
}

/// What went with a turn.
#[derive(Default)]
pub(crate) struct RemovedTurn {
    pub(crate) passages: usize,
    pub(crate) removed: Removed,
    pub(crate) observations: usize,
    pub(crate) entities: usize,
}

/// Removes a turn with everything derived from it. The caller brings the source up to date.
fn remove(connection: &Connection, source_id: i64, n: u32) -> Result<RemovedTurn> {
    let facts = graph::remove_observations(connection, source_id, Some(n))?;
    let (passages, removed) = remove_pieces(connection, source_id, n)?;
    connection
        .prepare_cached("DELETE FROM turns WHERE source_id = ?1 AND n = ?2")?
        .execute(params![source_id, n])?;
    Ok(RemovedTurn {
        passages,
        removed,
        observations: facts.observations,
        entities: facts.entities,
    })
}

fn remove_pieces(connection: &Connection, source_id: i64, n: u32) -> Result<(usize, Removed)> {
    let passages: Vec<i64> = connection
        .prepare_cached("SELECT id FROM passages WHERE source_id = ?1 AND n = ?2")?
        .query_map(params![source_id, n], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut removed = Removed::default();
    for passage in &passages {
        removed += index::delete(connection, *passage)?;
    }
    Ok((passages.len(), removed))
}

/// Deletes a single turn.
pub(crate) fn delete_turn(connection: &Connection, source_id: i64, n: u32) -> Result<RemovedTurn> {
    let removed = remove(connection, source_id, n)?;
    vectors::forget_model_if_unused(connection)?;
    update_times(connection, source_id)?;
    Ok(removed)
}

/// The turn the caller stored under a key.
pub(crate) fn turn_with_key(
    connection: &Connection,
    conversation: &str,
    key: &str,
) -> Result<StoredTurn> {
    let (source_id, _) = sources::info_of_kind(connection, conversation, SourceKind::Conversation)?;
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {TURN_COLUMNS} FROM turns WHERE source_id = ?1 AND key = ?2"
    ))?;
    let mut rows = statement.query(params![source_id, key])?;
    let row = rows.next()?.ok_or_else(|| {
        Error::NotFound(Missing::Key {
            conversation: conversation.to_owned(),
            key: key.to_owned(),
        })
    })?;
    stored_turn(connection, source_id, conversation, row)
}
