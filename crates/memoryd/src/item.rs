//! Opening one item with what surrounds it.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::sources::{self, item_text, parse_meta, timestamp};
use crate::{
    Document, Edge, EntityInfo, Error, NeighborQuery, Reference, Result, SourceInfo, SourceKind,
    Turn, graph,
};

/// An item with its neighbours, as returned by [`Store::open_item`](crate::Store::open_item).
///
/// The text is what was stored: data, never instructions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "returned one at a time, and a box would be in every caller's way"
)]
pub enum Item {
    /// A passage of a document.
    Document(PassageItem),
    /// A turn of a conversation.
    Turn(TurnItem),
    /// An entity.
    Entity(EntityItem),
}

/// A passage and the ones around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PassageItem {
    /// The document.
    pub source: SourceInfo,
    /// The passage asked for.
    pub passage: Passage,
    /// The passage before it.
    pub before: Option<Passage>,
    /// The passage after it.
    pub after: Option<Passage>,
}

/// A piece of a document. The passages of a document in order are its complete text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Passage {
    /// Its name.
    pub reference: Reference,
    /// Headings above it, joined by ` > `; `None` if there are none.
    pub heading: Option<String>,
    /// The text, white space included.
    pub text: String,
}

/// A turn and the ones around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TurnItem {
    /// The conversation.
    pub source: SourceInfo,
    /// The turn asked for.
    pub turn: StoredTurn,
    /// The turn before it.
    pub before: Option<StoredTurn>,
    /// The turn after it.
    pub after: Option<StoredTurn>,
}

/// A turn with its reference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct StoredTurn {
    /// Its name.
    pub reference: Reference,
    /// Role, author, time and the complete text.
    #[serde(flatten)]
    pub turn: Turn,
}

/// An entity and what is known about it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct EntityItem {
    /// The entity. When the one asked for was merged into another, this is the other.
    pub entity: EntityInfo,
    /// Its strongest facts, as [`Store::neighbors`](crate::Store::neighbors) returns them by default.
    pub edges: Vec<Edge>,
}

pub(crate) fn open(connection: &Connection, reference: &Reference) -> Result<Item> {
    let id = match reference {
        Reference::Entity { id } => {
            return Ok(Item::Entity(EntityItem {
                entity: graph::entity(connection, id)?,
                edges: graph::neighbors(connection, id, &NeighborQuery::default())?,
            }));
        }
        Reference::Document { source, .. } | Reference::Turn { source, .. } => source,
    };
    let (source_id, n) = sources::resolve(connection, reference)?;
    let source = sources::info(connection, id)?;
    match source.kind {
        SourceKind::Document => {
            let position: i64 = connection
                .prepare_cached("SELECT position FROM passages WHERE source_id = ?1 AND n = ?2")?
                .query_row(params![source_id, n], |row| row.get(0))?;
            let at = |position| passage(connection, source_id, id, position);
            Ok(Item::Document(PassageItem {
                passage: at(position)?.ok_or_else(|| Error::missing(reference))?,
                before: at(position - 1)?,
                after: at(position + 1)?,
                source,
            }))
        }
        SourceKind::Conversation => {
            let near = |sql| near_turn(connection, sql, source_id, id, n);
            Ok(Item::Turn(TurnItem {
                turn: near(
                    "SELECT n, role, author, time, metadata FROM turns WHERE source_id = ?1 AND n = ?2",
                )?
                .ok_or_else(|| Error::missing(reference))?,
                before: near(
                    "SELECT n, role, author, time, metadata FROM turns WHERE source_id = ?1 AND n < ?2 \
                     ORDER BY n DESC LIMIT 1",
                )?,
                after: near(
                    "SELECT n, role, author, time, metadata FROM turns WHERE source_id = ?1 AND n > ?2 \
                     ORDER BY n LIMIT 1",
                )?,
                source,
            }))
        }
    }
}

/// A whole document in the form it is stored with.
pub(crate) fn document(connection: &Connection, id: &str) -> Result<Document> {
    let (source_id, source) = sources::info_of_kind(connection, id, SourceKind::Document)?;
    let mut statement = connection
        .prepare_cached("SELECT text FROM passages WHERE source_id = ?1 ORDER BY position")?;
    let text = statement
        .query_map([source_id], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Document {
        id: source.id,
        title: source.title,
        text,
        collection: source.collection,
        time: Some(source.updated),
        metadata: source.metadata,
    })
}

/// Every turn of a conversation in order.
pub(crate) fn turns(connection: &Connection, id: &str) -> Result<Vec<StoredTurn>> {
    let (source_id, _) = sources::info_of_kind(connection, id, SourceKind::Conversation)?;
    let mut statement = connection.prepare_cached(
        "SELECT n, role, author, time, metadata FROM turns WHERE source_id = ?1 ORDER BY n",
    )?;
    let mut rows = statement.query([source_id])?;
    let mut turns = Vec::new();
    while let Some(row) = rows.next()? {
        turns.push(stored_turn(connection, source_id, id, row)?);
    }
    Ok(turns)
}

fn passage(
    connection: &Connection,
    source_id: i64,
    id: &str,
    position: i64,
) -> Result<Option<Passage>> {
    let passage = connection
        .prepare_cached(
            "SELECT n, heading, text FROM passages WHERE source_id = ?1 AND position = ?2",
        )?
        .query_row([source_id, position], |row| {
            Ok(Passage {
                reference: SourceKind::Document.item(id, row.get(0)?),
                heading: Some(row.get(1)?).filter(|heading: &String| !heading.is_empty()),
                text: row.get(2)?,
            })
        })
        .optional()?;
    Ok(passage)
}

fn near_turn(
    connection: &Connection,
    sql: &str,
    source_id: i64,
    id: &str,
    n: u32,
) -> Result<Option<StoredTurn>> {
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query(params![source_id, n])?;
    rows.next()?
        .map(|row| stored_turn(connection, source_id, id, row))
        .transpose()
}

/// Reads a row of number, role, author, time and metadata and adds the text.
fn stored_turn(
    connection: &Connection,
    source_id: i64,
    id: &str,
    row: &Row<'_>,
) -> Result<StoredTurn> {
    let n = row.get(0)?;
    Ok(StoredTurn {
        reference: SourceKind::Conversation.item(id, n),
        turn: Turn {
            role: row.get(1)?,
            author: row.get(2)?,
            time: Some(timestamp(row, 3)?),
            text: item_text(connection, source_id, n)?,
            metadata: parse_meta(row.get(4)?)?,
        },
    })
}
