//! Export and import as JSON Lines.
//!
//! The first line is a header, the last one counts the records between them, so a file that was cut off is noticed.
//! Sources come with their passages or turns, then relations, entities, merges, observations and vectors. Edges are
//! not written because they follow from the observations.

use std::io::{BufRead, Write};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::index::{self, NewPassage};
use crate::db::meta;
use crate::model::check_key;
use crate::redact::{Redaction, RedactionPass};
use crate::sources::{self, NewSource, meta_text, parse_meta, timestamp};
use crate::vectors::{self, PassageVector};
use crate::{
    Entity, Error, Language, Observation, RelationSpec, Result, SourceKind, Timestamp, Turn, graph,
};

const FORMAT_VERSION: u32 = 1;
/// Observations and vectors handed on at a time during an import.
const BATCH: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Record {
    /// Always the first line.
    Memoryd {
        version: u32,
        languages: Vec<Language>,
        first_n: u32,
        vector_model: Option<String>,
    },
    Source {
        id: String,
        kind: SourceKind,
        title: Option<String>,
        collection: Option<String>,
        created: Timestamp,
        updated: Timestamp,
        #[serde(default)]
        meta: Value,
        next_n: u32,
    },
    /// Of the document above.
    Passage {
        n: u32,
        #[serde(flatten)]
        piece: Piece,
    },
    /// Of the conversation above.
    Turn {
        n: u32,
        role: String,
        author: Option<String>,
        time: Timestamp,
        parts: Vec<Piece>,
    },
    Relation(RelationSpec),
    Entity {
        #[serde(flatten)]
        entity: Entity,
        declared: bool,
    },
    Merge {
        duplicate: String,
        into: String,
    },
    Observation(Observation),
    Vector(PassageVector),
    /// Always the last line.
    End {
        records: usize,
    },
}

#[derive(Serialize, Deserialize)]
struct Piece {
    heading: String,
    text: String,
}

pub(crate) fn export(connection: &Connection, writer: &mut dyn Write) -> Result<()> {
    let mut output = Output { writer, records: 0 };
    output.write(&Record::Memoryd {
        version: FORMAT_VERSION,
        languages: meta::languages(connection)?,
        first_n: meta::get(connection, meta::FIRST_N)?.unwrap_or(0),
        vector_model: meta::get(connection, meta::VECTOR_MODEL)?,
    })?;
    export_sources(connection, &mut output)?;
    for spec in graph::declared_specs(connection)? {
        output.write(&Record::Relation(spec))?;
    }
    export_graph(connection, &mut output)?;
    export_vectors(connection, &mut output)?;
    let records = output.records;
    output.write(&Record::End { records })?;
    output.writer.flush()?;
    Ok(())
}

struct Output<'a> {
    writer: &'a mut dyn Write,
    records: usize,
}

impl Output<'_> {
    fn write(&mut self, record: &Record) -> Result<()> {
        serde_json::to_writer(&mut *self.writer, record).map_err(std::io::Error::from)?;
        self.writer.write_all(b"\n")?;
        self.records += 1;
        Ok(())
    }
}

fn export_sources(connection: &Connection, output: &mut Output<'_>) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT id, name, kind, title, collection, created, updated, meta, next_n FROM sources ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let source_id: i64 = row.get(0)?;
        let kind = SourceKind::parse(&row.get::<_, String>(2)?)?;
        output.write(&Record::Source {
            id: row.get(1)?,
            kind,
            title: row.get(3)?,
            collection: row.get(4)?,
            created: timestamp(row, 5)?,
            updated: timestamp(row, 6)?,
            meta: parse_meta(row.get(7)?)?,
            next_n: row.get(8)?,
        })?;
        match kind {
            SourceKind::Document => export_passages(connection, source_id, output)?,
            SourceKind::Conversation => export_turns(connection, source_id, output)?,
        }
    }
    Ok(())
}

fn export_passages(connection: &Connection, source_id: i64, output: &mut Output<'_>) -> Result<()> {
    let mut statement = connection.prepare_cached(
        "SELECT n, heading, text FROM passages WHERE source_id = ?1 ORDER BY position",
    )?;
    let mut rows = statement.query([source_id])?;
    while let Some(row) = rows.next()? {
        output.write(&Record::Passage {
            n: row.get(0)?,
            piece: Piece {
                heading: row.get(1)?,
                text: row.get(2)?,
            },
        })?;
    }
    Ok(())
}

fn export_turns(connection: &Connection, source_id: i64, output: &mut Output<'_>) -> Result<()> {
    let mut turns = connection.prepare_cached(
        "SELECT n, role, author, time FROM turns WHERE source_id = ?1 ORDER BY n",
    )?;
    let mut pieces = connection.prepare_cached(
        "SELECT heading, text FROM passages WHERE source_id = ?1 AND n = ?2 ORDER BY part",
    )?;
    let mut rows = turns.query([source_id])?;
    while let Some(row) = rows.next()? {
        let n: u32 = row.get(0)?;
        let parts = pieces
            .query_map(params![source_id, n], |row| {
                Ok(Piece {
                    heading: row.get(0)?,
                    text: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        output.write(&Record::Turn {
            n,
            role: row.get(1)?,
            author: row.get(2)?,
            time: timestamp(row, 3)?,
            parts,
        })?;
    }
    Ok(())
}

fn export_graph(connection: &Connection, output: &mut Output<'_>) -> Result<()> {
    let mut statement =
        connection.prepare("SELECT id, key, kind, attrs, declared FROM entities ORDER BY id")?;
    let mut names =
        connection.prepare("SELECT name FROM names WHERE entity_id = ?1 ORDER BY position")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let mut names = names
            .query_map([row.get::<_, i64>(0)?], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        if names.is_empty() {
            return Err(Error::corrupt("an entity has no name"));
        }
        output.write(&Record::Entity {
            entity: Entity {
                id: row.get(1)?,
                kind: row.get(2)?,
                attrs: parse_meta(row.get(3)?)?,
                name: names.remove(0),
                aliases: names,
            },
            declared: row.get(4)?,
        })?;
    }

    let mut statement = connection.prepare(
        "SELECT e.key, target.key FROM entities e JOIN entities target ON target.id = e.merged_into \
         ORDER BY e.id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        output.write(&Record::Merge {
            duplicate: row.get(0)?,
            into: row.get(1)?,
        })?;
    }

    let mut statement = connection.prepare("SELECT id FROM observations ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        output.write(&Record::Observation(graph::observation(
            connection,
            row.get(0)?,
        )?))?;
    }
    Ok(())
}

fn export_vectors(connection: &Connection, output: &mut Output<'_>) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT s.kind, s.name, p.n, p.part, v.embedding FROM vectors v \
         JOIN passages p ON p.id = v.passage_id JOIN sources s ON s.id = p.source_id ORDER BY v.seq",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let kind = SourceKind::parse(&row.get::<_, String>(0)?)?;
        output.write(&Record::Vector(PassageVector {
            reference: kind.item(&row.get::<_, String>(1)?, row.get(2)?),
            part: row.get(3)?,
            vector: vectors::from_blob(&row.get::<_, Vec<u8>>(4)?).collect(),
        }))?;
    }
    Ok(())
}

/// Fills an empty store.
pub(crate) fn import(
    connection: &Connection,
    redaction: &Redaction,
    reader: &mut dyn BufRead,
) -> Result<()> {
    let mut import = Import {
        connection,
        redaction,
        vector_model: None,
        source: None,
        observations: Vec::new(),
        vectors: Vec::new(),
    };
    let mut records = 0;
    let mut finished = false;
    let mut line = String::new();
    let mut number = 0;
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        number += 1;
        let at_line = |error| on_line(error, number);
        if finished {
            return Err(at_line(malformed("nothing may follow the end record")));
        }
        let record: Record = serde_json::from_str(&line)
            .map_err(|error| at_line(malformed(format!("not a record: {error}"))))?;
        match record {
            Record::Memoryd {
                version,
                languages,
                first_n,
                vector_model,
            } if records == 0 => {
                if version != FORMAT_VERSION {
                    let reason = format!("format version {version} is not supported");
                    return Err(at_line(malformed(reason)));
                }
                meta::set_languages(connection, &languages)?;
                meta::set(connection, meta::FIRST_N, first_n)?;
                import.vector_model = vector_model;
            }
            _ if records == 0 => {
                return Err(at_line(malformed("the file does not start with a header")));
            }
            Record::End { records: expected } => {
                if expected != records {
                    let reason = format!("expected {expected} records, found {records}");
                    return Err(at_line(malformed(reason)));
                }
                import.flush().map_err(at_line)?;
                finished = true;
            }
            record => import.record(record).map_err(at_line)?,
        }
        records += 1;
    }
    if !finished {
        return Err(on_line(malformed("the end record is missing"), number));
    }
    Ok(())
}

fn malformed(reason: impl Into<String>) -> Error {
    Error::invalid("record", reason)
}

/// Turns errors the content is to blame for into import errors and leaves the others alone.
fn on_line(error: Error, line: usize) -> Error {
    let content_error = match &error {
        Error::Busy | Error::Io(_) => false,
        Error::Storage(cause) => cause
            .downcast_ref::<rusqlite::Error>()
            .and_then(rusqlite::Error::sqlite_error_code)
            .is_some_and(|code| code == rusqlite::ErrorCode::ConstraintViolation),
        _ => true,
    };
    if content_error {
        Error::Import {
            line,
            reason: error.to_string(),
        }
    } else {
        error
    }
}

struct Import<'a> {
    connection: &'a Connection,
    redaction: &'a Redaction,
    vector_model: Option<String>,
    source: Option<CurrentSource>,
    observations: Vec<Observation>,
    vectors: Vec<PassageVector>,
}

/// The source the following passages or turns belong to.
struct CurrentSource {
    id: i64,
    kind: SourceKind,
    next_n: u32,
    position: i64,
}

impl Import<'_> {
    fn record(&mut self, record: Record) -> Result<()> {
        match record {
            Record::Memoryd { .. } | Record::End { .. } => Err(malformed("a second header")),
            Record::Source {
                id,
                kind,
                title,
                collection,
                created,
                updated,
                meta,
                next_n,
            } => {
                check_key("id", &id)?;
                let mut redaction = RedactionPass::new(self.redaction);
                let row = sources::insert(
                    self.connection,
                    &NewSource {
                        kind,
                        name: &id,
                        title: redaction.optional(title.as_deref()).as_deref(),
                        collection: collection.as_deref(),
                        created,
                        updated,
                        meta: meta_text(&redaction.json(&meta)).as_deref(),
                        next_n,
                    },
                )?;
                self.source = Some(CurrentSource {
                    id: row,
                    kind,
                    next_n,
                    position: 0,
                });
                Ok(())
            }
            Record::Passage { n, piece } => self.pieces(SourceKind::Document, n, &[piece]),
            Record::Turn {
                n,
                role,
                author,
                time,
                parts,
            } => {
                check_key("role", &role)?;
                if parts.is_empty() {
                    return Err(malformed("a turn without parts"));
                }
                self.pieces(SourceKind::Conversation, n, &parts)?;
                let turn = Turn {
                    author,
                    ..Turn::new(role, "")
                };
                match &self.source {
                    Some(source) => {
                        sources::insert_turn(self.connection, source.id, n, &turn, time)
                    }
                    None => Err(malformed("a turn without a conversation")),
                }
            }
            Record::Relation(spec) => graph::declare_relation(self.connection, &spec),
            Record::Entity { entity, declared } => {
                graph::put_entity(self.connection, self.redaction, &entity, declared)
            }
            Record::Merge { duplicate, into } => {
                graph::restore_merge(self.connection, &duplicate, &into)
            }
            Record::Observation(observation) => {
                self.observations.push(observation);
                if self.observations.len() == BATCH {
                    self.flush()?;
                }
                Ok(())
            }
            Record::Vector(vector) => {
                self.vectors.push(vector);
                if self.vectors.len() == BATCH {
                    self.flush()?;
                }
                Ok(())
            }
        }
    }

    fn pieces(&mut self, kind: SourceKind, n: u32, pieces: &[Piece]) -> Result<()> {
        let source = match &mut self.source {
            Some(source) if source.kind == kind => source,
            _ => return Err(malformed(format!("this item belongs under a {kind}"))),
        };
        if n >= source.next_n {
            return Err(malformed(format!(
                "number {n} is not below next_n {}",
                source.next_n
            )));
        }
        let mut redaction = RedactionPass::new(self.redaction);
        for (part, piece) in (0..).zip(pieces) {
            index::insert(
                self.connection,
                &NewPassage {
                    source_id: source.id,
                    position: source.position,
                    n,
                    part,
                    heading: &redaction.text(&piece.heading),
                    text: &redaction.text(&piece.text),
                },
            )?;
            source.position += 1;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        graph::observe(self.connection, self.redaction, &self.observations)?;
        self.observations.clear();
        if !self.vectors.is_empty() {
            let model = self
                .vector_model
                .as_deref()
                .ok_or_else(|| malformed("vectors, but no model in the header"))?;
            vectors::put(self.connection, model, &self.vectors)?;
            self.vectors.clear();
        }
        Ok(())
    }
}
