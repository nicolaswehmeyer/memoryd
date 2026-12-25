//! Results as text. The command line prints it, the MCP server sends it without the colours.

use std::fmt::Write;

use anstyle::{AnsiColor, Style};
use memoryd::{
    Context, Deleted, Document, Edge, EntityInfo, HistoryEntry, Hit, Item, Language, Mention,
    Object, Observed, Origin, Passage, PendingHint, Reference, RelationSpec, SourceInfo, Stats,
    Stored, StoredTurn, Timestamp,
};

const REFERENCE: Style = AnsiColor::Cyan.on_default();
const STRONG: Style = Style::new().bold();
const FAINT: Style = Style::new().dimmed();

pub fn stored(stored: &Stored, item: &str) -> String {
    let same_text = stored.added == 0 && stored.changed == 0 && stored.removed == 0;
    let status = if stored.created {
        "added"
    } else if same_text && !stored.metadata_changed {
        "unchanged"
    } else {
        "updated"
    };
    let mut counts = vec![if stored.created {
        count(stored.added, item)
    } else if same_text {
        count(stored.unchanged, item)
    } else {
        format!("{} new", count(stored.added, item))
    }];
    for (number, what) in [
        (if same_text { 0 } else { stored.unchanged }, "unchanged"),
        (stored.changed, "changed"),
        (stored.removed, "removed"),
        (stored.redacted, "redacted"),
    ] {
        if number > 0 {
            counts.push(format!("{number} {what}"));
        }
    }
    if stored.observations_removed > 0 {
        counts.push(format!(
            "{} deleted with them",
            count(stored.observations_removed, "fact")
        ));
    }
    if stored.metadata_changed {
        counts.push("new title, collection or time".to_owned());
    }
    format!(
        "{status:9}  {}  {}\n",
        paint(REFERENCE, &stored.source),
        paint(FAINT, &counts.join(", "))
    )
}

pub fn observed(observed: &Observed) -> String {
    let mut text = format!("{} stored", count(observed.added, "fact"));
    if observed.unchanged > 0 {
        let _ = write!(text, ", {} already known", observed.unchanged);
    }
    if observed.redacted > 0 {
        let _ = write!(text, ", {} redacted", observed.redacted);
    }
    text.push('\n');
    if !observed.entities_created.is_empty() {
        let names: Vec<String> = observed
            .entities_created
            .iter()
            .map(|id| paint(REFERENCE, id))
            .collect();
        let _ = writeln!(text, "new entities: {}", names.join(", "));
    }
    text
}

pub fn deleted(deleted: &Deleted) -> String {
    let counts: Vec<String> = [
        // The passages of a conversation are the pieces of its turns.
        (
            if deleted.turns == 0 {
                deleted.passages
            } else {
                0
            },
            "passage",
        ),
        (deleted.turns, "turn"),
        (deleted.vectors, "vector"),
        (deleted.hints, "hint"),
        (deleted.observations, "fact"),
        (deleted.entities, "entity"),
    ]
    .into_iter()
    .filter(|(number, _)| *number > 0)
    .map(|(number, what)| count(number, what))
    .collect();
    let counts = if counts.is_empty() {
        "an empty source".to_owned()
    } else {
        counts.join(", ")
    };
    let rest = if deleted.purged {
        ""
    } else {
        "\nanother process is reading the store, so the text stays in its log; run `memoryd purge` when it has finished"
    };
    format!("deleted {counts}{rest}\n")
}

/// The text for a prompt; nothing for a search without hits.
pub fn context(context: &Context) -> String {
    if context.text.is_empty() {
        return String::new();
    }
    clean(&context.text) + "\n"
}

pub fn hits(hits: &[Hit]) -> String {
    let blocks: Vec<String> = hits.iter().map(hit).collect();
    blocks.join("\n")
}

fn hit(hit: &Hit) -> String {
    let title = match (&hit.title, &hit.heading) {
        // The path of headings usually starts with the title.
        (Some(title), Some(heading)) if !heading.starts_with(title.as_str()) => {
            Some(format!("{title} > {heading}"))
        }
        (title, heading) => heading.clone().or_else(|| title.clone()),
    };
    let details = [
        title.map(|title| paint(STRONG, &title)),
        hit.author
            .as_deref()
            .or(hit.role.as_deref())
            .map(|who| paint(FAINT, who)),
        hit.collection.as_deref().map(|name| paint(FAINT, name)),
        hit.store
            .as_deref()
            .map(|name| paint(FAINT, &format!("[{name}]"))),
        hit.time.map(|time| paint(FAINT, &minute(time))),
        hit.truncated.then(|| paint(FAINT, "(cut)")),
    ];
    let mut text = heading(&hit.reference, details);
    if !hit.merged.is_empty() {
        let merged: Vec<String> = hit.merged.iter().map(Reference::to_string).collect();
        let line = format!("with {}", merged.join(", "));
        let _ = writeln!(text, "  {}", paint(FAINT, &line));
    }
    text + &indent(&hit.text)
}

pub fn pending_hints(pending: &[PendingHint]) -> String {
    let block = |item: &PendingHint| {
        let title = item.title.as_deref().map(|title| paint(STRONG, title));
        heading(&item.reference, [title]) + &indent(&item.text)
    };
    let blocks: Vec<String> = pending.iter().map(block).collect();
    blocks.join("\n")
}

pub fn item(item: &Item) -> String {
    let mut text = String::new();
    match item {
        Item::Document(item) => {
            text += &source_line(&item.source);
            for passage in item.before.iter().chain([&item.passage]).chain(&item.after) {
                text += "\n";
                text += &passage_block(passage, passage.reference == item.passage.reference);
            }
        }
        Item::Turn(item) => {
            text += &source_line(&item.source);
            for turn in item.before.iter().chain([&item.turn]).chain(&item.after) {
                text += "\n";
                text += &turn_block(turn, turn.reference == item.turn.reference);
            }
        }
        Item::Entity(item) => {
            text += &entity(&item.entity);
            if !item.edges.is_empty() {
                text += "\n";
                text += &edges(&item.edges);
            }
        }
        // A kind of item that is newer than this command.
        other => text = format!("{other:?}\n"),
    }
    text
}

/// The text alone, so that it can be written to a file.
pub fn document(document: &Document) -> String {
    let mut text = clean(&document.text);
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

pub fn conversation(source: &SourceInfo, turns: &[StoredTurn]) -> String {
    let mut text = source_line(source);
    for turn in turns {
        text += "\n";
        text += &turn_block(turn, false);
    }
    text
}

fn source_line(source: &SourceInfo) -> String {
    let details = [
        source.title.as_deref().map(|title| paint(STRONG, title)),
        source.collection.as_deref().map(|name| paint(FAINT, name)),
        Some(paint(FAINT, &minute(source.updated))),
    ];
    let details: Vec<String> = details.into_iter().flatten().collect();
    format!(
        "{} {}  {}\n",
        source.kind,
        paint(REFERENCE, &source.id),
        details.join("  ")
    )
}

/// The item asked for is marked with `>`.
fn marked(is_asked_for: bool, line: String) -> String {
    if is_asked_for {
        format!("> {line}")
    } else {
        line
    }
}

fn passage_block(passage: &Passage, is_asked_for: bool) -> String {
    let title = passage.heading.as_deref().map(|text| paint(STRONG, text));
    marked(is_asked_for, heading(&passage.reference, [title])) + &indent(passage.text.trim())
}

fn turn_block(stored: &StoredTurn, is_asked_for: bool) -> String {
    let turn = &stored.turn;
    let details = [
        Some(paint(STRONG, &turn.role)),
        turn.author.as_deref().map(|author| paint(STRONG, author)),
        turn.time.map(|time| paint(FAINT, &minute(time))),
    ];
    marked(is_asked_for, heading(&stored.reference, details)) + &indent(turn.text.trim())
}

pub fn entity(entity: &EntityInfo) -> String {
    let mut text = entities(std::slice::from_ref(entity));
    if !entity.merged.is_empty() {
        let _ = writeln!(text, "  merged: {}", clean(&entity.merged.join(", ")));
    }
    if !entity.attrs.is_null() {
        let _ = writeln!(text, "  attributes: {}", clean(&entity.attrs.to_string()));
    }
    text
}

pub fn entities(entities: &[EntityInfo]) -> String {
    let rows = entities.iter().map(|entity| {
        let aliases = if entity.aliases.is_empty() {
            String::new()
        } else {
            format!("also {}", entity.aliases.join(", "))
        };
        [
            (REFERENCE, reference_to(&entity.id)),
            (STRONG, entity.name.clone()),
            (FAINT, entity.kind.clone().unwrap_or_default()),
            (FAINT, aliases),
        ]
    });
    table(rows)
}

pub fn edges(edges: &[Edge]) -> String {
    table(edges.iter().map(edge_row))
}

fn edge_row(edge: &Edge) -> [(Style, String); 6] {
    let period = match edge.valid_to {
        Some(end) => format!("{} to {}", day(edge.valid_from), day(end)),
        None => format!("since {}", day(edge.valid_from)),
    };
    [
        (REFERENCE, reference_to(&edge.subject)),
        (Style::new(), edge.relation.clone()),
        object_cell(&edge.object),
        (FAINT, period),
        (FAINT, format!("seen {}", times(edge.count))),
        (FAINT, format!("weight {:.2}", edge.weight)),
    ]
}

pub fn history(entries: &[HistoryEntry]) -> String {
    let blocks: Vec<String> = entries
        .iter()
        .map(|entry| {
            let observations = table(entry.observations.iter().map(|observation| {
                let source = match &observation.source {
                    Some(Origin::Item(reference)) => reference.to_string(),
                    Some(Origin::Source(id)) => id.clone(),
                    Some(other) => format!("{other:?}"),
                    None => "no source".to_owned(),
                };
                let time = observation.at.map(minute).unwrap_or_default();
                [(FAINT, format!("  {time}")), (REFERENCE, source)]
            }));
            table([edge_row(&entry.edge)]) + &observations
        })
        .collect();
    blocks.join("\n")
}

pub fn mentions(mentions: &[Mention]) -> String {
    table(mentions.iter().map(|mention| {
        [
            (REFERENCE, reference_to(&mention.entity)),
            (STRONG, mention.name.clone()),
            (Style::new(), format!("{:?}", mention.text)),
            (FAINT, format!("{}..{}", mention.start, mention.end)),
        ]
    }))
}

pub fn relations(relations: &[RelationSpec]) -> String {
    table(relations.iter().map(|relation| {
        let kind = format!("{:?}", relation.kind).to_lowercase();
        let half_life = relation
            .half_life_days
            .map(|days| format!("half-life {days} days"));
        [
            (STRONG, relation.name.clone()),
            (Style::new(), kind),
            (FAINT, half_life.unwrap_or_default()),
        ]
    }))
}

pub fn sources(sources: &[SourceInfo]) -> String {
    table(sources.iter().map(|source| {
        [
            (REFERENCE, source.id.clone()),
            (Style::new(), source.kind.to_string()),
            (FAINT, minute(source.updated)),
            (FAINT, source.collection.clone().unwrap_or_default()),
            (STRONG, source.title.clone().unwrap_or_default()),
        ]
    }))
}

pub fn stats(stats: &Stats) -> String {
    let is_told = stats.languages != [Language::Automatic];
    let found = stats.detected.iter().filter_map(|found| found.language);
    let languages: Vec<String> = if is_told {
        stats.languages.clone()
    } else {
        found.collect()
    }
    .into_iter()
    .map(|language| language.name().to_lowercase())
    .collect();
    let mut rows = vec![
        ("documents", stats.documents.to_string()),
        ("conversations", stats.conversations.to_string()),
        ("turns", stats.turns.to_string()),
        ("passages", stats.passages.to_string()),
        ("entities", stats.entities.to_string()),
        ("facts", stats.observations.to_string()),
        ("edges", stats.edges.to_string()),
        ("vectors", stats.vectors.to_string()),
        ("hints", stats.hints.to_string()),
    ];
    if let (Some(model), Some(dimension)) = (&stats.vector_model, stats.vector_dimension) {
        rows.push(("vector model", format!("{model}, {dimension} dimensions")));
    }
    rows.push(("languages", languages.join(", ")));
    if stats.typeahead {
        rows.push(("typeahead", "on".to_owned()));
    }
    rows.push(("schema", stats.schema_version.to_string()));
    rows.push(("size", format!("{} KiB", stats.file_bytes.div_ceil(1024))));
    table(
        rows.into_iter()
            .map(|(name, value)| [(FAINT, name.to_owned()), (Style::new(), value)]),
    )
}

pub fn languages(languages: &[crate::languages::Listed]) -> String {
    if languages.is_empty() {
        return "none\n".to_owned();
    }
    table(languages.iter().map(|language| {
        let passages = language
            .passages
            .map(|passages| count(usize::try_from(passages).unwrap_or(usize::MAX), "passage"));
        [
            (STRONG, language.code.to_owned()),
            (Style::new(), language.name.to_owned()),
            (Style::new(), passages.unwrap_or_default()),
        ]
    }))
}

/// The words of a hint.
pub fn hint(hint: &crate::hints::Shown) -> String {
    let text = if hint.text.is_empty() {
        "nothing to add"
    } else {
        &hint.text
    };
    clean(text) + "\n"
}

fn reference_to(entity: &str) -> String {
    format!("entity:{entity}")
}

fn object_cell(object: &Object) -> (Style, String) {
    match object {
        Object::Entity(id) => (REFERENCE, reference_to(id)),
        Object::Value(text) => (STRONG, text.clone()),
        other => (STRONG, format!("{other:?}")),
    }
}

fn heading<const N: usize>(reference: &Reference, details: [Option<String>; N]) -> String {
    let mut line = paint(REFERENCE, &reference.to_string());
    for detail in details.into_iter().flatten() {
        line += "  ";
        line += &detail;
    }
    line + "\n"
}

#[cfg(feature = "models")]
pub fn models(models: &[crate::models::Listed]) -> String {
    table(models.iter().map(|model| {
        let place = if model.downloaded {
            model.folder.as_str()
        } else {
            "not downloaded"
        };
        [
            (STRONG, model.name.to_owned()),
            (
                Style::new(),
                format!("{} MB", (model.bytes + 500_000) / 1_000_000),
            ),
            (Style::new(), model.origin.to_owned()),
            (FAINT, place.to_owned()),
        ]
    }))
}

/// Rows with aligned columns, two spaces apart.
fn table<const N: usize>(rows: impl IntoIterator<Item = [(Style, String); N]>) -> String {
    let rows: Vec<[(Style, String); N]> = rows
        .into_iter()
        .map(|row| row.map(|(style, cell)| (style, clean(&cell).replace('\n', " "))))
        .collect();
    let mut widths = [0; N];
    for row in &rows {
        for (width, (_, cell)) in widths.iter_mut().zip(row) {
            *width = cell.chars().count().max(*width);
        }
    }
    let mut text = String::new();
    for row in &rows {
        let mut gap = 0;
        for ((style, cell), width) in row.iter().zip(widths) {
            if !cell.is_empty() {
                let _ = write!(text, "{:gap$}{style}{cell}{style:#}", "");
                gap = 0;
            }
            // Written only before another cell, so that no line ends in spaces.
            gap += width - cell.chars().count() + if width > 0 { 2 } else { 0 };
        }
        text.push('\n');
    }
    text
}

fn paint(style: Style, text: &str) -> String {
    format!("{style}{}{style:#}", clean(text))
}

fn indent(text: &str) -> String {
    clean(text)
        .lines()
        .map(|line| {
            if line.is_empty() {
                "\n".to_owned()
            } else {
                format!("  {line}\n")
            }
        })
        .collect()
}

/// Stored text must not be able to control the terminal.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => char::REPLACEMENT_CHARACTER,
            c => c,
        })
        .collect()
}

pub fn count(number: usize, what: &str) -> String {
    match (number, what) {
        (1, _) => format!("1 {what}"),
        (_, "entity") => format!("{number} entities"),
        _ => format!("{number} {what}s"),
    }
}

fn times(count: u64) -> String {
    if count == 1 {
        "once".to_owned()
    } else {
        format!("{count} times")
    }
}

fn day(time: Timestamp) -> String {
    time.to_string().chars().take(10).collect()
}

/// UTC, for example `2026-03-01 09:30`.
fn minute(time: Timestamp) -> String {
    time.to_string()
        .chars()
        .take(16)
        .collect::<String>()
        .replace('T', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        anstream::adapter::strip_str(text).to_string()
    }

    #[test]
    fn columns_line_up_and_lines_do_not_end_in_spaces() {
        let cell = |text: &str| (STRONG, text.to_owned());
        let text = table([
            [cell("a"), cell(""), cell("x")],
            [cell("long"), cell("é"), cell("")],
        ]);
        assert_eq!(plain(&text), "a        x\nlong  é\n");
    }

    #[test]
    fn stored_text_cannot_control_the_terminal() {
        assert_eq!(indent("a\u{1b}[2Jb\r\n\nc"), "  a\u{fffd}[2Jb\n\n  c\n");
    }
}
