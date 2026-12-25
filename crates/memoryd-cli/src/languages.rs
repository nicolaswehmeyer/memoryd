//! The languages of a store, whose words are recognised in all their forms.

use clap::{Args, Subcommand};
use memoryd::{Language, Store};
use serde::Serialize;

use crate::failure::{Failure, warn};
use crate::output::Output;
use crate::render;
use crate::store::Location;

/// The languages of a new store, where a configuration can set them once.
const VARIABLE: &str = "MEMORYD_LANGUAGES";
/// For a store without stemming, and for passages in none of the languages.
const NONE: &str = "none";
/// Building the index of fewer passages again takes less than a second.
const LARGE: u64 = 20_000;

/// Several languages, separated by commas.
#[derive(Clone, Debug)]
pub struct Languages(Vec<Language>);

/// For the commands that create a store if there is none.
#[derive(Args)]
pub struct NewStore {
    /// Take the text of a store that this creates for these languages only, as in de,en, see `memoryd languages list`; an
    /// existing store must have the same [env: MEMORYD_LANGUAGES] [default: auto, each text in its own language]
    #[arg(long, value_name = "CODES", value_parser = parse)]
    languages: Option<Languages>,
}

impl NewStore {
    /// Those asked for, and whether that was in this very command.
    pub fn asked(&self) -> Result<Option<(Vec<Language>, bool)>, Failure> {
        if let Some(Languages(languages)) = &self.languages {
            return Ok(Some((languages.clone(), true)));
        }
        match std::env::var(VARIABLE) {
            Ok(text) if !text.trim().is_empty() => match parse(&text) {
                Ok(Languages(languages)) => Ok(Some((languages, false))),
                Err(reason) => Err(Failure::Usage(format!("{VARIABLE}: {reason}"))),
            },
            _ => Ok(None),
        }
    }
}

/// What to do about a store that has other languages than those that were asked for. Building its index again without a
/// word could take long and would change what is found, so that is left to its own command. A variable is meant for many
/// stores, so it is no reason to stop.
pub fn compare(store: &Store, asked: &[Language], is_explicit: bool) -> Result<(), Failure> {
    let has = store.languages()?;
    if are_same(&has, asked) {
        return Ok(());
    }
    let reason = format!(
        "the store has {} and not {}, which only counts for a new store; `memoryd languages set {}` changes it and builds \
         the index again",
        in_words(&has),
        in_words(asked),
        codes(asked),
    );
    if is_explicit {
        return Err(Failure::Failed(reason));
    }
    warn(&format!("{VARIABLE}: {reason}"));
    Ok(())
}

fn are_same(some: &[Language], others: &[Language]) -> bool {
    some.len() == others.len() && some.iter().all(|language| others.contains(language))
}

fn in_words(languages: &[Language]) -> String {
    match languages {
        [] => "no language".to_owned(),
        [Language::Automatic] => "every language".to_owned(),
        [one] => format!("the language {}", one.name()),
        several => {
            let names: Vec<_> = several.iter().map(|language| language.name()).collect();
            format!("the languages {}", names.join(", "))
        }
    }
}

fn codes(languages: &[Language]) -> String {
    if languages.is_empty() {
        return NONE.to_owned();
    }
    let codes: Vec<_> = languages.iter().map(|language| language.code()).collect();
    codes.join(",")
}

fn parse(text: &str) -> Result<Languages, String> {
    let words = text.split([',', ' ']).filter(|word| !word.is_empty());
    let words: Vec<&str> = words.collect();
    if let [word] = words[..]
        && word.eq_ignore_ascii_case(NONE)
    {
        return Ok(Languages(Vec::new()));
    }
    let mut languages = Vec::new();
    for word in words {
        let is_meant = |language: &Language| {
            word.eq_ignore_ascii_case(language.code()) || word.eq_ignore_ascii_case(language.name())
        };
        let mut all = Language::ALL.into_iter().chain([Language::Automatic]);
        let language = all.find(is_meant).ok_or_else(|| {
            format!("there is no language {word:?}; `memoryd languages list` has them all")
        })?;
        if !languages.contains(&language) {
            languages.push(language);
        }
    }
    if languages.is_empty() {
        return Err(format!("name a language, auto or {NONE}"));
    }
    if languages.len() > 1 && languages.contains(&Language::Automatic) {
        return Err("auto has every language and stands alone".to_owned());
    }
    Ok(Languages(languages))
}

#[derive(Subcommand)]
pub enum Command {
    /// Show the languages of the store, and how many passages are in each
    Show,
    Set(Set),
    /// List every language there is, with its code. Words of others are found as they are written, with another ending too
    List,
}

/// Change the languages of the store and build its text index again
///
/// With auto, the default, every text is taken for the language it is written in. A list is a restriction, for a store in
/// which that goes wrong: what does not tell its language is then in the first one.
///
/// Stored text, references, vectors and hints stay as they are. With 100,000 turns it took 7 seconds to German, whose
/// compounds are taken apart, and 2 to English; it grows with the text. Until it is done others search the store as it was,
/// and their writes wait, but fail after ten seconds. Nothing happens when the store has these languages already.
#[derive(Args)]
pub struct Set {
    /// auto, or codes or names, as in de en; none keeps words as they are written
    #[arg(required = true, value_name = "CODE", value_parser = parse)]
    languages: Vec<Languages>,
}

#[derive(Serialize)]
pub struct Listed {
    pub code: &'static str,
    pub name: &'static str,
    /// In a store.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passages: Option<u64>,
}

impl Listed {
    fn new(language: Language) -> Self {
        Self {
            code: language.code(),
            name: language.name(),
            passages: None,
        }
    }
}

/// Those that were chosen, and those that were found.
fn of_store(store: &Store) -> Result<Vec<Listed>, Failure> {
    let stats = store.stats()?;
    let mut listed: Vec<Listed> = Vec::new();
    for language in stats.languages {
        let is_one = language != Language::Automatic;
        listed.push(Listed {
            passages: is_one.then_some(0),
            ..Listed::new(language)
        });
    }
    for found in stats.detected {
        let language = found.language.map(Listed::new);
        let language = language.unwrap_or(Listed {
            code: NONE,
            name: "None of them",
            passages: None,
        });
        let known = listed.iter_mut().find(|known| known.code == language.code);
        match known {
            Some(known) => known.passages = Some(found.passages),
            None => listed.push(Listed {
                passages: Some(found.passages),
                ..language
            }),
        }
    }
    Ok(listed)
}

impl Command {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        match self {
            Self::List => {
                let all = Language::ALL.into_iter().chain([Language::Automatic]);
                output.list(&all.map(Listed::new).collect::<Vec<_>>(), render::languages)
            }
            Self::Show => location.with(|store| show(store, output)),
            Self::Set(Set { languages }) => {
                let codes: Vec<String> = languages.iter().map(|Languages(l)| codes(l)).collect();
                // Together, so that a language named twice counts once and `none` stands alone.
                let Languages(languages) = parse(&codes.join(",")).map_err(Failure::Usage)?;
                location.with(|store| {
                    set(store, &languages)?;
                    show(store, output)
                })
            }
        }
    }
}

fn show(store: &Store, output: Output) -> Result<(), Failure> {
    output.list(&of_store(store)?, render::languages)
}

fn set(store: &Store, languages: &[Language]) -> Result<(), Failure> {
    let passages = store.stats()?.passages;
    if passages >= LARGE && !are_same(&store.languages()?, languages) {
        warn(&format!(
            "building the text index of {passages} passages again, which takes a while"
        ));
    }
    Ok(store.set_languages(languages)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_codes_and_names() {
        let parsed = |text| parse(text).map(|Languages(languages)| languages);
        let both = vec![Language::German, Language::English];
        for text in ["de,en", "DE en", "German, english", "de,de,en"] {
            assert_eq!(parsed(text).unwrap(), both, "{text}");
        }
        assert_eq!(parsed("none").unwrap(), []);
        assert_eq!(parsed("auto").unwrap(), [Language::Automatic]);
        for text in ["", ",", "xx", "de,none", "auto,de"] {
            assert!(parsed(text).is_err(), "{text}");
        }
    }
}
