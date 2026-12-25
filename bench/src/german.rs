//! Speed and size with German text, in which a word also finds the compounds it is a part of.
//!
//! Two texts, both generated and the same on every machine. The worst case has compounds in every fourth place, made of a few
//! thousand invented nouns, so that a noun is a part of hundreds of different ones. The ordinary case is prose: paragraphs
//! written for this purpose, repeated with other names, numbers, places and compounds.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use memoryd::{Language, Options, Query, Store, Turn};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::metrics::Random;
use crate::provenance::Provenance;
use crate::run::write_json;
use crate::speed::{Latency, latency};

/// One paragraph in each line. `{k}` is a name, `{o}` a place, `{n}` a number and `{c}` a compound.
const PROSE: &str = include_str!("german/prose.txt");
/// Nouns that make up compounds in the prose, as they are at the start of one: with the letters that join them.
const PROSE_NOUNS: &str = "Abend Arbeits Bahn Bau Berg Bild Blumen Boden Brief Brot Brücken Buch Dach Dampf Druck Eisen Farb \
    Fenster Feuer Fisch Flaschen Garten Gäste Geld Gemüse Gewichts Glas Hafen Halte Hand Haus Heizungs Herbst Holz Hosen \
    Hühner Industrie Kabel Kaffee Karten Keller Kinder Kirchen Kleider Kohlen Kraft Kranken Küchen Kunst Lager Lampen Land \
    Leder Leitungs Licht Luft Markt Maschinen Mauer Mehl Metall Milch Möbel Motor Müll Nacht Obst Ofen Papier Pferde \
    Pflanzen Platten Post Rad Rechnungs Regen Reise Rohr Sand Schiffs Schlaf Schlüssel Schnee Schrank Schul See Seiden \
    Sommer Spiel Stadt Stahl Stein Steuer Strand Straßen Strom Tal Tisch Ton Tor Treppen Uhren Verkehrs Versicherungs \
    Vertrags Vogel Wald Wand Wasser Weg Wein Werkstatt Winter Wohnungs Woll Zahn Zeit Zeitungs Ziegel Zimmer Zucker";
const PROSE_ENDS: &str = "abdeckung anlage ausgabe bank bedarf betrieb bild boden brett bruch dach decke dienst druck fabrik \
    farbe fenster fläche förderung gebühr gerät geschäft gestell gitter glas griff gruppe halle händler haus karte kasse \
    kasten kiste klappe kosten kreis lager lampe leitung lieferung liste maschine mauer meister messer motor nummer ofen \
    ordnung plan platte platz preis prüfung raum rechnung regal rohr sammlung schaden schein schild schloss schlüssel \
    schrank schutz seil spiegel steuer stoff straße stück stuhl tafel tasche teil tisch tonne tor treppe uhr verein \
    verkauf versicherung vertrag vorrat waage wagen wand wechsel weg werk werkstatt zähler zeichnung zettel zug";
const NAMES: &str = "Alma Anouk Arne Birte Bosse Carlo Dörte Edda Eike Elif Emil Enno Fenja Finja Friederike Gesa Greta Hanno \
    Henrike Ida Ilka Imke Jannis Jella Jonte Jule Karla Keno Kjell Lasse Leif Levke Liv Lotte Malte Marit Merle Mika Milo \
    Neele Nils Ole Pia Raik Rieke Ronja Selma Silke Smilla Sönke Sven Tjark Tomke Ulla Vera Wiebke Yannick";
const PLACES: &str = "Altenrode Birkenau Dornheim Elmstedt Falkenried Grünwalde Hainburg Kaltbach Lindenau Marktsee Neukamp \
    Osterwiek Quellendorf Rabenau Steinfurt Tannheim Ulmbach Walddorf Westerholz Ziegelhain";

/// Of the worst case.
const NOUNS: usize = 3000;
const WORDS_PER_TURN: usize = 40;
const COMMON_NOUNS: usize = 30;
const STOP_WORDS: [&str; 8] = ["der", "die", "und", "ist", "nicht", "mit", "auf", "für"];

const TURNS_PER_CONVERSATION: usize = 20;
const QUERIES: usize = 200;

#[derive(Serialize, Deserialize)]
pub struct German {
    pub provenance: Provenance,
    pub measured: Vec<Measured>,
}

#[derive(Serialize, Deserialize)]
pub struct Measured {
    /// `compounds` or `prose`.
    pub text: String,
    /// The language of the store. English is there to compare: the same text without compounds.
    pub language: String,
    pub passages: u64,
    /// Seconds to store the text, twenty turns in each transaction.
    pub ingest_seconds: f64,
    pub file_mib: f64,
    pub queries: Vec<Queries>,
    /// What the index for search while somebody types costs with turns of this length.
    pub typeahead: Option<Typeahead>,
}

#[derive(Serialize, Deserialize)]
pub struct Typeahead {
    pub adds_mib: f64,
    /// Like [`Measured::ingest_seconds`], in a store that has the index.
    pub ingest_seconds: f64,
}

#[derive(Serialize, Deserialize)]
pub struct Queries {
    pub kind: String,
    pub latency: Latency,
    pub hits: f64,
}

/// The two texts.
enum Text {
    Compounds {
        nouns: Vec<String>,
    },
    Prose {
        paragraphs: Vec<&'static str>,
        starts: Vec<&'static str>,
        ends: Vec<&'static str>,
    },
}

impl Text {
    fn compounds() -> Self {
        const STARTS: [&str; 18] = [
            "b", "d", "f", "g", "k", "l", "m", "n", "p", "r", "s", "t", "v", "z", "sch", "st",
            "br", "kl",
        ];
        const VOWELS: [&str; 7] = ["a", "e", "i", "o", "u", "au", "ei"];
        let mut random = Random::new(21);
        let mut noun = || {
            let mut word = String::new();
            for _ in 0..2 + random.below(2) {
                word += STARTS[random.below(STARTS.len())];
                word += VOWELS[random.below(VOWELS.len())];
            }
            word + STARTS[random.below(14)]
        };
        Self::Compounds {
            nouns: (0..NOUNS).map(|_| noun()).collect(),
        }
    }

    fn prose() -> Self {
        let words = |list: &'static str| list.split_ascii_whitespace().collect();
        Self::Prose {
            paragraphs: PROSE.lines().collect(),
            starts: words(PROSE_NOUNS),
            ends: words(PROSE_ENDS),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Compounds { .. } => "compounds",
            Self::Prose { .. } => "prose",
        }
    }

    fn turn(&self, random: &mut Random) -> String {
        match self {
            Self::Compounds { nouns } => {
                // The first ones are the most frequent.
                let noun = |random: &mut Random| {
                    let place = (0..3).map(|_| random.below(NOUNS)).min();
                    nouns[place.unwrap_or(0)].as_str()
                };
                let word = |place: usize| match place % 4 {
                    0 => STOP_WORDS[random.below(STOP_WORDS.len())].to_owned(),
                    1 => {
                        let link = ["", "s", "en"][random.below(3)];
                        format!("{}{link}{}", noun(random), noun(random))
                    }
                    _ => noun(random).to_owned(),
                };
                (0..WORDS_PER_TURN).map(word).collect::<Vec<_>>().join(" ")
            }
            Self::Prose {
                paragraphs,
                starts,
                ends,
            } => {
                let mut text = String::new();
                let mut rest = paragraphs[random.below(paragraphs.len())];
                while let Some((before, after)) = rest.split_once('{') {
                    let (slot, after) = after.split_once('}').unwrap_or((after, ""));
                    text += before;
                    match slot {
                        "k" => text += one_of(NAMES, random),
                        "o" => text += one_of(PLACES, random),
                        "n" => text += &(2 + random.below(180)).to_string(),
                        _ => {
                            text += starts[rare(random, starts.len())];
                            text += ends[rare(random, ends.len())];
                        }
                    }
                    rest = after;
                }
                text + rest
            }
        }
    }

    /// The nouns that are asked for, the most frequent first.
    fn nouns(&self) -> Vec<String> {
        match self {
            Self::Compounds { nouns } => nouns.clone(),
            Self::Prose { ends, .. } => ends.iter().map(|end| (*end).to_owned()).collect(),
        }
    }
}

fn one_of(list: &'static str, random: &mut Random) -> &'static str {
    let words: Vec<_> = list.split_ascii_whitespace().collect();
    words[random.below(words.len())]
}

/// A place of a list of which the first ones are taken more often.
fn rare(random: &mut Random, count: usize) -> usize {
    random.below(count).min(random.below(count))
}

pub fn run(sizes: &[u64], output: &Path) -> Result<PathBuf> {
    let provenance = Provenance::collect()?;
    let folder = output.join(provenance.folder());
    let mut measured = Vec::new();
    for &size in sizes {
        for text in [Text::compounds(), Text::prose()] {
            for language in [Language::German, Language::English] {
                eprintln!("{size} passages of {}, {}", text.name(), language.code());
                measured.push(measure(&text, language, size)?);
            }
        }
    }
    fs::create_dir_all(&folder)?;
    let result = German {
        provenance,
        measured,
    };
    write_json(&folder.join("german.json"), &result)?;
    Ok(folder)
}

struct Filled {
    store: Store,
    passages: u64,
    seconds: f64,
    file_mib: f64,
    _directory: TempDir,
}

fn fill(text: &Text, language: Language, size: u64, typeahead: bool) -> Result<Filled> {
    let directory = tempfile::tempdir()?;
    let options = Options::default().languages(vec![language]);
    let store = Store::open(directory.path().join("memory.db"), options)?;
    if typeahead {
        store.set_typeahead(true)?;
    }
    let mut random = Random::new(22);
    let (mut seconds, mut passages, mut number) = (0.0, 0, 0);
    while passages < size {
        let turns: Vec<Turn> = (0..TURNS_PER_CONVERSATION)
            .map(|_| Turn::new("user", text.turn(&mut random)))
            .collect();
        let start = Instant::now();
        let stored = store.put_turns(format!("conversation-{number}"), &turns)?;
        seconds += start.elapsed().as_secs_f64();
        passages += stored.added as u64;
        number += 1;
    }
    Ok(Filled {
        file_mib: store.stats()?.file_bytes as f64 / f64::from(1 << 20),
        store,
        passages,
        seconds,
        _directory: directory,
    })
}

fn measure(text: &Text, language: Language, size: u64) -> Result<Measured> {
    let Filled {
        store,
        passages,
        seconds,
        file_mib,
        _directory,
    } = fill(text, language, size, false)?;
    let nouns = text.nouns();
    let mut queries = Vec::new();
    for (kind, count, among) in [
        ("one common noun", 1, COMMON_NOUNS),
        ("one noun", 1, nouns.len()),
        ("three nouns", 3, nouns.len()),
        ("eight nouns", 8, nouns.len()),
        ("one compound", 0, nouns.len()),
    ] {
        let mut random = Random::new(23);
        let texts: Vec<String> = (0..QUERIES)
            .map(|_| {
                let mut noun = || nouns[random.below(among)].as_str();
                if count == 0 {
                    return format!("{}{}", noun(), noun());
                }
                let words: Vec<_> = (0..count).map(|_| noun()).collect();
                words.join(" ")
            })
            .collect();
        let hits = Cell::new(0);
        let latency = latency(&texts, |text| {
            hits.set(hits.get() + store.search(Query::new(text.as_str()))?.len());
            Ok(())
        })?;
        queries.push(Queries {
            kind: kind.to_owned(),
            latency,
            hits: hits.get() as f64 / QUERIES as f64,
        });
    }
    Ok(Measured {
        text: text.name().to_owned(),
        language: language.code().to_owned(),
        passages,
        ingest_seconds: seconds,
        file_mib,
        queries,
        typeahead: typeahead(text, language, size, file_mib)?,
    })
}

fn typeahead(
    text: &Text,
    language: Language,
    size: u64,
    without_mib: f64,
) -> Result<Option<Typeahead>> {
    let with = fill(text, language, size, true)?;
    Ok(Some(Typeahead {
        adds_mib: with.file_mib - without_mib,
        ingest_seconds: with.seconds,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both texts have what they are for, and every noun that is asked for is somewhere.
    #[test]
    fn a_small_run_finds_the_nouns() {
        for text in [Text::compounds(), Text::prose()] {
            let measured = measure(&text, Language::German, 400).unwrap();
            assert_eq!(measured.passages, 400);
            assert!(
                measured.queries[..4]
                    .iter()
                    .all(|queries| queries.hits > 1.0)
            );
        }
    }

    #[test]
    fn every_slot_is_filled() {
        let mut random = Random::new(1);
        for _ in 0..200 {
            let turn = Text::prose().turn(&mut random);
            assert!(!turn.contains(['{', '}']), "{turn}");
        }
        assert_eq!(
            Text::compounds().turn(&mut Random::new(1)),
            Text::compounds().turn(&mut Random::new(1))
        );
    }
}
