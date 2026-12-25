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
/// For a store that keeps words as they are written.
const NONE: &str = "none";
/// Building the index of fewer passages again takes less than a second.
const LARGE: u64 = 20_000;

/// Several languages, separated by commas.
#[derive(Clone, Debug)]
pub struct Languages(Vec<Language>);

/// For the commands that create a store if there is none.
#[derive(Args)]
pub struct NewStore {
    /// Languages of a store that this creates, as in de or de,en, see `memoryd languages list`; an existing one must have the
    /// same [env: MEMORYD_LANGUAGES] [default: en]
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
        let language = Language::ALL.into_iter().find(is_meant).ok_or_else(|| {
            format!("there is no language {word:?}; `memoryd languages list` has them all")
        })?;
        if !languages.contains(&language) {
            languages.push(language);
        }
    }
    if languages.is_empty() {
        return Err(format!("name a language, or {NONE}"));
    }
    Ok(Languages(languages))
}

#[derive(Subcommand)]
pub enum Command {
    /// Show the languages of the store
    Show,
    Set(Set),
    /// List every language there is, with its code
    List,
}

/// Change the languages of the store and build its text index again
///
/// Stored text, references, vectors and hints stay as they are. With 100,000 turns it took 7 seconds to German, whose
/// compounds are taken apart, and 2 to English; it grows with the text. Until it is done others search the store as it was,
/// and their writes wait, but fail after ten seconds. Nothing happens when the store has these languages already.
#[derive(Args)]
pub struct Set {
    /// Codes or names, as in de en; none keeps words as they are written
    #[arg(required = true, value_name = "CODE", value_parser = parse)]
    languages: Vec<Languages>,
}

#[derive(Serialize)]
pub struct Listed {
    pub code: &'static str,
    pub name: &'static str,
}

fn listed(languages: &[Language]) -> Vec<Listed> {
    let listed = |language: &Language| Listed {
        code: language.code(),
        name: language.name(),
    };
    languages.iter().map(listed).collect()
}

impl Command {
    pub fn run(self, location: &Location, output: Output) -> Result<(), Failure> {
        match self {
            Self::List => output.list(&listed(&Language::ALL), render::languages),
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
    output.list(&listed(&store.languages()?), render::languages)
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
        for text in ["", ",", "xx", "de,none"] {
            assert!(parsed(text).is_err(), "{text}");
        }
    }
}
