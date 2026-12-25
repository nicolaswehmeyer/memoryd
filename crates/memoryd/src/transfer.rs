//! Export and import as JSON Lines.
//!
//! The first line is a header, the last one counts the records between them, so a file that was cut off is noticed.
//! Sources come with their passages or turns and their hints, then relations, entities, merges, observations and vectors. Edges are
//! not written because they follow from the observations.
//!
//! The records are types of their own and not those of the API, so that a change to the API cannot change the format.

use std::io::{BufRead, BufWriter, Read, Write};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::conversations::insert_turn;
use crate::db::index::{self, NewPassage};
use crate::db::{meta, typeahead};
use crate::graph::{CheckedEntity, CheckedObservations};
use crate::model::check_key;
use crate::redact::{Redaction, RedactionPass};
use crate::sources::{self, NewSource, meta_text, parse_meta, timestamp};
use crate::vectors::{self, PassageVector};
use crate::{
    Entity, Error, Hint, Language, Object, Observation, Origin, PassageSizes, Reference,
    RelationKind, RelationSpec, Result, SourceKind, Timestamp, Turn, graph, hints,
};

/// Raise this when the meaning of a record changes or a field is added that a reader must not ignore.
/// Version 1 had no metadata for turns, and that of a source was called `meta`. Version 2 had no hints and no keys. Version 3
/// did not know the language `auto`.
const FORMAT_VERSION: u32 = 4;
/// Longest line an import reads. A text may have [`MAX_TEXT_BYTES`](crate::model::MAX_TEXT_BYTES), and JSON needs up to
/// six bytes for one.
const MAX_LINE_BYTES: u64 = 8 * crate::model::MAX_TEXT_BYTES as u64;
const WRITE_BUFFER_BYTES: usize = 64 * 1024;
/// Observations and vectors handed on at a time during an import.
const BATCH: usize = 4096;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Record {
    /// Always the first line.
    Memoryd {
        version: u32,
        languages: Vec<Language>,
        passage_sizes: Sizes,
        first_n: u32,
        vector_model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vector_min_similarity: Option<f64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        typeahead: bool,
    },
    Source {
        id: String,
        kind: SourceKind,
        title: Option<String>,
        collection: Option<String>,
        created: Timestamp,
        updated: Timestamp,
        #[serde(default, alias = "meta")]
        metadata: Value,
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
        #[serde(default, skip_serializing_if = "Value::is_null")]
        metadata: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        parts: Vec<Piece>,
    },
    /// About the source above or one of its items.
    Hint {
        target: Place,
        text: String,
    },
    Relation {
        name: String,
        kind: Kind,
        half_life_days: Option<f64>,
    },
    Entity {
        id: String,
        kind: Option<String>,
        name: String,
        #[serde(default)]
        aliases: Vec<String>,
        #[serde(default)]
        attrs: Value,
        declared: bool,
    },
    Merge {
        duplicate: String,
        into: String,
    },
    Observation {
        subject: String,
        relation: String,
        object: Target,
        time: Timestamp,
        weight: f64,
        source: Option<Place>,
    },
    Vector {
        reference: Reference,
        #[serde(default)]
        part: u32,
        vector: Vec<f32>,
    },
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

/// The sizes the passages were split with.
#[derive(Serialize, Deserialize)]
struct Sizes {
    tail: usize,
    target_min: usize,
    target_max: usize,
    max: usize,
}

impl From<PassageSizes> for Sizes {
    fn from(sizes: PassageSizes) -> Self {
        Self {
            tail: sizes.tail,
            target_min: sizes.target_min,
            target_max: sizes.target_max,
            max: sizes.max,
        }
    }
}

impl From<Sizes> for PassageSizes {
    fn from(sizes: Sizes) -> Self {
        Self {
            tail: sizes.tail,
            target_min: sizes.target_min,
            target_max: sizes.target_max,
            max: sizes.max,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    State,
    Event,
}

/// The object of an observation.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Target {
    Entity(String),
    Value(String),
}

/// Where an observation was found, or what a hint is about.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Place {
    Item(Reference),
    Source(String),
}

impl From<Origin> for Place {
    fn from(origin: Origin) -> Self {
        match origin {
            Origin::Item(reference) => Self::Item(reference),
            Origin::Source(id) => Self::Source(id),
        }
    }
}

impl From<Place> for Origin {
    fn from(place: Place) -> Self {
        match place {
            Place::Item(reference) => Self::Item(reference),
            Place::Source(id) => Self::Source(id),
        }
    }
}

pub(crate) fn export(connection: &Connection, writer: &mut dyn Write) -> Result<()> {
    let mut output = Output {
        // Serialising JSON writes token by token, which would be a system call each for a file.
        writer: BufWriter::with_capacity(WRITE_BUFFER_BYTES, writer),
        records: 0,
    };
    output.write(&Record::Memoryd {
        version: FORMAT_VERSION,
        languages: meta::languages(connection)?,
        passage_sizes: meta::passage_sizes(connection)?.into(),
        first_n: meta::get(connection, meta::FIRST_N)?.unwrap_or(0),
        vector_model: meta::get(connection, meta::VECTOR_MODEL)?,
        vector_min_similarity: vectors::min_similarity(connection)?,
        typeahead: typeahead::is_on(connection)?,
    })?;
    export_sources(connection, &mut output)?;
    for spec in graph::declared_specs(connection)? {
        output.write(&Record::Relation {
            name: spec.name,
            kind: match spec.kind {
                RelationKind::State => Kind::State,
                RelationKind::Event => Kind::Event,
            },
            half_life_days: spec.half_life_days,
        })?;
    }
    export_graph(connection, &mut output)?;
    export_vectors(connection, &mut output)?;
    let records = output.records;
    output.write(&Record::End { records })?;
    output.writer.flush()?;
    Ok(())
}

struct Output<'a> {
    writer: BufWriter<&'a mut dyn Write>,
    records: usize,
}

impl Output<'_> {
    fn write(&mut self, record: &Record) -> Result<()> {
        serde_json::to_writer(&mut self.writer, record).map_err(std::io::Error::from)?;
        self.writer.write_all(b"\n")?;
        self.records += 1;
        Ok(())
    }
}

fn export_sources(connection: &Connection, output: &mut Output<'_>) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT id, name, kind, title, collection, created, updated, metadata, next_n FROM sources ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let source_id: i64 = row.get(0)?;
        let kind = SourceKind::parse(&row.get::<_, String>(2)?)?;
        let id: String = row.get(1)?;
        output.write(&Record::Source {
            id: id.clone(),
            kind,
            title: row.get(3)?,
            collection: row.get(4)?,
            created: timestamp(row, 5)?,
            updated: timestamp(row, 6)?,
            metadata: parse_meta(row.get(7)?)?,
            next_n: row.get(8)?,
        })?;
        match kind {
            SourceKind::Document => export_passages(connection, source_id, output)?,
            SourceKind::Conversation => export_turns(connection, source_id, output)?,
        }
        for hint in hints::of_source(connection, kind, &id, source_id)? {
            output.write(&Record::Hint {
                target: hint.target.into(),
                text: hint.text,
            })?;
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
        "SELECT n, role, author, time, metadata, key FROM turns WHERE source_id = ?1 ORDER BY n",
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
            metadata: parse_meta(row.get(4)?)?,
            key: row.get(5)?,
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
            id: row.get(1)?,
            kind: row.get(2)?,
            attrs: parse_meta(row.get(3)?)?,
            name: names.remove(0),
            aliases: names,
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
        let observation = graph::observation(connection, row.get(0)?)?;
        output.write(&Record::Observation {
            subject: observation.subject,
            relation: observation.relation,
            object: match observation.object {
                Object::Entity(id) => Target::Entity(id),
                Object::Value(text) => Target::Value(text),
            },
            time: observation
                .at
                .ok_or_else(|| Error::corrupt("an observation has no time"))?,
            weight: observation.weight,
            source: observation.source.map(Place::from),
        })?;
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
        output.write(&Record::Vector {
            reference: kind.item(&row.get::<_, String>(1)?, row.get(2)?),
            part: row.get(3)?,
            vector: vectors::from_blob(&row.get::<_, Vec<u8>>(4)?).collect(),
        })?;
    }
    Ok(())
}

/// Fills an empty store.
pub(crate) fn import(
    connection: &Connection,
    redaction: &Redaction,
    reader: &mut dyn BufRead,
) -> Result<()> {
    let mut vector_threshold = None;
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
    let mut line = Vec::new();
    let mut number = 0;
    loop {
        line.clear();
        // One byte more than allowed tells a line that is too long from one that just fits.
        let mut limited = Read::take(&mut *reader, MAX_LINE_BYTES + 1);
        if limited.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        number += 1;
        let at_line = |error| on_line(error, number);
        if line.len() as u64 > MAX_LINE_BYTES {
            let reason = format!("the line is longer than {MAX_LINE_BYTES} bytes");
            return Err(at_line(malformed(reason)));
        }
        if finished {
            return Err(at_line(malformed("nothing may follow the end record")));
        }
        let record: Record = serde_json::from_slice(&line)
            .map_err(|error| at_line(malformed(format!("not a record: {error}"))))?;
        match record {
            Record::Memoryd {
                version,
                mut languages,
                passage_sizes,
                first_n,
                vector_model,
                vector_min_similarity,
                typeahead,
            } if records == 0 => {
                if !(1..=FORMAT_VERSION).contains(&version) {
                    let reason = format!("format version {version} is not supported");
                    return Err(at_line(malformed(reason)));
                }
                if version < 4 && languages == [Language::English] {
                    // It was the default, as in the upgrade of a file.
                    languages = vec![Language::Automatic];
                }
                meta::set_languages(connection, &languages)?;
                let sizes = passage_sizes.into();
                PassageSizes::validate(&sizes).map_err(at_line)?;
                meta::set_passage_sizes(connection, &sizes)?;
                meta::set(connection, meta::FIRST_N, first_n)?;
                import.vector_model = vector_model;
                vector_threshold = vector_min_similarity;
                typeahead::set(connection, typeahead)?;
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
                if vector_threshold.is_some() {
                    vectors::set_min_similarity(connection, vector_threshold).map_err(at_line)?;
                }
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
        Error::Busy | Error::Io(_) | Error::Redaction(_) => false,
        Error::Storage(cause) => cause.code() == Some(rusqlite::ErrorCode::ConstraintViolation),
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
                metadata,
                next_n,
            } => {
                check_key("source.id", &id)?;
                if let Some(collection) = &collection {
                    check_key("source.collection", collection)?;
                }
                let mut redaction = RedactionPass::new(self.redaction);
                let title = redaction.optional(title.as_deref())?;
                let metadata = meta_text("source.metadata", &redaction.json(&metadata)?)?;
                let row = sources::insert(
                    self.connection,
                    &NewSource {
                        kind,
                        name: &id,
                        title: title.as_deref(),
                        collection: collection.as_deref(),
                        created,
                        updated,
                        meta: metadata.as_deref(),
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
                metadata,
                key,
                parts,
            } => {
                check_key("turn.role", &role)?;
                if let Some(author) = &author {
                    check_key("turn.author", author)?;
                }
                if let Some(key) = &key {
                    check_key("turn.key", key)?;
                }
                if parts.is_empty() {
                    return Err(malformed("a turn without parts"));
                }
                let source = self.current(SourceKind::Conversation)?.id;
                let turn = Turn {
                    author,
                    key,
                    ..Turn::new(role, "")
                };
                // Before its pieces, because the author is part of their index entries.
                let metadata = RedactionPass::new(self.redaction).json(&metadata)?;
                let metadata = meta_text("turn.metadata", &metadata)?;
                insert_turn(self.connection, source, n, &turn, time, metadata.as_deref())?;
                self.pieces(SourceKind::Conversation, n, &parts)
            }
            Record::Hint { target, text } => {
                let hint = [Hint::new(target.into(), text)];
                let checked = hints::check(self.redaction, &hint)?;
                hints::put(self.connection, &checked, false)?;
                Ok(())
            }
            Record::Relation {
                name,
                kind,
                half_life_days,
            } => {
                let spec = RelationSpec {
                    name,
                    kind: match kind {
                        Kind::State => RelationKind::State,
                        Kind::Event => RelationKind::Event,
                    },
                    half_life_days,
                };
                graph::declare_relation(self.connection, &spec)
            }
            Record::Entity {
                id,
                kind,
                name,
                aliases,
                attrs,
                declared,
            } => {
                let entity = Entity {
                    id,
                    kind,
                    name,
                    aliases,
                    attrs,
                };
                let checked = CheckedEntity::new(self.redaction, &entity)?;
                graph::put_entity(self.connection, &checked, declared)
            }
            Record::Merge { duplicate, into } => {
                graph::restore_merge(self.connection, &duplicate, &into)
            }
            Record::Observation {
                subject,
                relation,
                object,
                time,
                weight,
                source,
            } => {
                self.observations.push(Observation {
                    subject,
                    relation,
                    object: match object {
                        Target::Entity(id) => Object::Entity(id),
                        Target::Value(text) => Object::Value(text),
                    },
                    at: Some(time),
                    weight,
                    source: source.map(Origin::from),
                });
                if self.observations.len() == BATCH {
                    self.flush()?;
                }
                Ok(())
            }
            Record::Vector {
                reference,
                part,
                vector,
            } => {
                self.vectors.push(PassageVector {
                    reference,
                    part,
                    vector,
                });
                if self.vectors.len() == BATCH {
                    self.flush()?;
                }
                Ok(())
            }
        }
    }

    fn current(&mut self, kind: SourceKind) -> Result<&mut CurrentSource> {
        match &mut self.source {
            Some(source) if source.kind == kind => Ok(source),
            _ => Err(malformed(format!("this item belongs under a {kind}"))),
        }
    }

    fn pieces(&mut self, kind: SourceKind, n: u32, pieces: &[Piece]) -> Result<()> {
        let (connection, redaction) = (self.connection, self.redaction);
        let source = self.current(kind)?;
        if n >= source.next_n {
            return Err(malformed(format!(
                "number {n} is not below next_n {}",
                source.next_n
            )));
        }
        let mut redaction = RedactionPass::new(redaction);
        for (part, piece) in (0..).zip(pieces) {
            index::insert(
                connection,
                &NewPassage {
                    source_id: source.id,
                    position: source.position,
                    n,
                    part,
                    heading: &redaction.text(&piece.heading)?,
                    text: &redaction.text(&piece.text)?,
                },
            )?;
            source.position += 1;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        let checked = CheckedObservations::new(self.redaction, &self.observations)?;
        graph::observe(self.connection, &checked)?;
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
