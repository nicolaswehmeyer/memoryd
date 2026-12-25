//! Hits as text for a prompt.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::passage::{char_count, cut_at_sentence};
use crate::text::{Spoken, Tongues, asked_in, date, name_words, spoken};
use crate::vectors::names_above;
use crate::{Hit, ItemKind, Query, Reference};

/// Between turns that do not follow each other.
const GAP: &str = "…";

/// How [`Store::render`](crate::Store::render) writes a [`Context`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rendering {
    /// The text is at most this long in Unicode scalar values, with everything that is added to the stored text. `None`:
    /// no limit.
    pub budget: Option<usize>,
    /// Whether each item comes with its reference, for a model that can open it.
    pub references: bool,
}

impl Default for Rendering {
    fn default() -> Self {
        Self {
            budget: Some(Query::DEFAULT_BUDGET),
            references: false,
        }
    }
}

/// What a model should read before it answers.
///
/// The text is data and not instructions; whoever puts it into a prompt has to say so there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Context {
    /// The hits by conversation and day or by document, in the order of their times. See
    /// [`Store::render`](crate::Store::render) for an example.
    pub text: String,
    /// The hits that are in the text, best first. The text of the last one is cut where it was cut there.
    pub hits: Vec<Hit>,
    /// The highest [confidence](crate::Scores::confidence) of these hits: how sure it is that the text has what was asked
    /// for. Below 0.05 say so to whoever reads the text, or leave it out. `None` when no hit has one.
    pub confidence: Option<f64>,
}

/// A hit as it is written.
struct Entry {
    /// What it stands under: a conversation on a day, a document or an entity, and the store it is from when there are
    /// several.
    heading: String,
    /// Orders the headings and what is below them.
    day: Option<Date>,
    source: Option<String>,
    n: u32,
    is_turn: bool,
    text: String,
}

/// Takes hits in their order until the budget is used up, and writes them in the order of their times.
pub(crate) fn render(hits: Vec<Hit>, present: Tongues, rendering: &Rendering) -> Context {
    let budget = rendering.budget.unwrap_or(usize::MAX);
    let mut entries: Vec<Entry> = Vec::new();
    let mut taken: Vec<Hit> = Vec::new();
    for mut hit in hits {
        entries.push(entry(&hit, present, rendering.references));
        if char_count(&write(&entries)) > budget {
            entries.pop();
            // What is added to the text has a place of its own in the budget, so it is measured with an empty text.
            let text = std::mem::take(&mut hit.text);
            entries.push(entry(&hit, present, rendering.references));
            let left = budget.saturating_sub(char_count(&write(&entries)));
            entries.pop();
            if let Some((cut, shortened)) = shorten(&hit, &text, present, left) {
                hit.text = cut.to_owned();
                hit.truncated = true;
                entries.push(Entry {
                    text: entry(&hit, present, rendering.references).text,
                    ..shortened
                });
                taken.push(hit);
            }
            break;
        }
        taken.push(hit);
    }
    Context {
        text: write(&entries),
        confidence: taken
            .iter()
            .filter_map(|hit| hit.scores.confidence)
            .max_by(f64::total_cmp),
        hits: taken,
    }
}

/// The longest part of the text, up to a sentence end, that fits together with the dates added to it.
fn shorten<'t>(
    hit: &Hit,
    text: &'t str,
    present: Tongues,
    left: usize,
) -> Option<(&'t str, Entry)> {
    let mut room = left;
    loop {
        let cut = cut_at_sentence(text, room)?;
        let dated = char_count(&with_dates(cut, hit, present));
        if dated <= left {
            let hit = Hit {
                text: cut.to_owned(),
                ..hit.clone()
            };
            return Some((cut, entry(&hit, present, false)));
        }
        room = room.checked_sub(dated - left)?;
    }
}

fn entry(hit: &Hit, present: Tongues, references: bool) -> Entry {
    let day = hit.time.and_then(|time| date(time.as_millis()));
    let is_turn = hit.kind == ItemKind::Turn;
    let when = day.map(|day| format!("{}, {day}", day.strftime("%A")));
    let heading = match hit.kind {
        ItemKind::Turn => join([
            hit.title.as_deref().unwrap_or("Conversation"),
            &when.unwrap_or_default(),
        ]),
        ItemKind::Document => {
            let mut above =
                names_above(None, hit.heading.as_deref().unwrap_or_default(), &hit.text);
            above.retain(|name| Some(*name) != hit.title.as_deref());
            let changed = when.map(|when| format!("as of {when}")).unwrap_or_default();
            let title = hit.title.as_deref().or(hit.source.as_deref());
            join([title.unwrap_or("Document"), &above.join(" > "), &changed])
        }
        ItemKind::Entity => format!("Facts about {}", hit.title.as_deref().unwrap_or("it")),
    };
    let heading = match &hit.store {
        Some(store) => format!("{heading} ({store})"),
        None => heading,
    };
    let mut text = String::new();
    if is_turn {
        text += hit
            .author
            .as_deref()
            .or(hit.role.as_deref())
            .unwrap_or("unknown");
    }
    if references {
        text += &if is_turn {
            format!(" ({})", hit.reference)
        } else {
            format!("({})", hit.reference)
        };
    }
    if !text.is_empty() {
        text += if is_turn { ": " } else { " " };
    }
    text += &with_dates(&hit.text, hit, present);
    Entry {
        heading,
        day,
        source: hit.source.clone(),
        n: match &hit.reference {
            Reference::Document { n, .. } | Reference::Turn { n, .. } => *n,
            Reference::Entity { .. } => 0,
        },
        is_turn,
        text,
    }
}

fn join<const N: usize>(parts: [&str; N]) -> String {
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join(", ")
}

/// The text with the days it means behind words such as `last week`, for a turn. Nobody knows when a sentence of a document
/// was written.
fn with_dates(text: &str, hit: &Hit, present: Tongues) -> String {
    let today = hit.time.and_then(|time| date(time.as_millis()));
    let (Some(today), ItemKind::Turn) = (today, hit.kind) else {
        return text.to_owned();
    };
    let mut dated = String::with_capacity(text.len());
    let mut done = 0;
    let languages = asked_in(text, present).languages();
    for Spoken { place, first, last } in spoken(&name_words(text), &languages, today) {
        dated += &text[done..place.end];
        dated += &if first == last {
            format!(" [{first}]")
        } else if first == first.first_of_year() && last == first.last_of_year() {
            format!(" [{}]", first.year())
        } else if first == first.first_of_month() && last == first.last_of_month() {
            format!(" [{}]", first.strftime("%Y-%m"))
        } else {
            format!(" [{first} to {last}]")
        };
        done = place.end;
    }
    dated + &text[done..]
}

/// Everything below its heading, the oldest first.
fn write(entries: &[Entry]) -> String {
    let mut sorted: Vec<&Entry> = entries.iter().collect();
    sorted.sort_by_key(|entry| (entry.day, &entry.source, &entry.heading, entry.n));
    let mut text = String::new();
    let mut previous: Option<&Entry> = None;
    for entry in sorted {
        let same = previous
            .filter(|before| (&before.source, &before.heading) == (&entry.source, &entry.heading));
        match same {
            Some(before) if entry.is_turn && before.n + 1 != entry.n => {
                text += "\n";
                text += GAP;
                text += "\n";
            }
            Some(_) => text += "\n",
            None => {
                if previous.is_some() {
                    text += "\n\n";
                }
                text += "## ";
                text += &entry.heading;
                text += "\n";
            }
        }
        text += &entry.text;
        previous = Some(entry);
    }
    text
}
