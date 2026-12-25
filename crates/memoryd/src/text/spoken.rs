//! Days a text means without a date: `yesterday`, `last week`, `two months ago`.
//!
//! They are counted from the day the text was written. Only what has one meaning is understood. `Next Friday` said on a
//! Monday can be this week's or the one after, `the last week` can be the seven days until now, and `in two weeks` can be
//! how long something took: these are left alone.

use std::ops::Range;

use jiff::ToSpan;
use jiff::civil::Date;

use super::{Language, NameWord};

/// A part of a text and the days it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spoken {
    /// Bytes of the text.
    pub(crate) place: Range<usize>,
    pub(crate) first: Date,
    pub(crate) last: Date,
}

type Words = &'static [&'static str];

/// The words of one language, folded. An entry with spaces stands for words that follow each other.
struct Phrases {
    /// Phrases for a single day, with its distance from today.
    days: &'static [(&'static str, i32)],
    /// `last` and `next`, in front of what they belong to.
    last: Words,
    next: Words,
    /// The same behind it, as in `la semana pasada`.
    last_behind: Words,
    next_behind: Words,
    /// Words in front of `last` or `next` that give it another meaning, as in `the last week`.
    not_behind: Words,
    week: Words,
    weekend: Words,
    month: Words,
    year: Words,
    /// From Monday on; empty where the names have several words or are declined.
    weekdays: Words,
    /// What stands before and behind a number and a unit.
    ago: &'static [(&'static str, &'static str)],
    /// The units behind a number: days, weeks, months, years.
    counted: [Words; 4],
    /// Words for one, two and so on.
    numbers: [Words; 12],
}

impl Language {
    #[expect(clippy::too_many_lines, reason = "a table")]
    fn phrases(self) -> Phrases {
        match self {
            Self::Automatic => Phrases {
                days: &[],
                last: &[],
                next: &[],
                last_behind: &[],
                next_behind: &[],
                not_behind: &[],
                week: &[],
                weekend: &[],
                month: &[],
                year: &[],
                weekdays: &[],
                ago: &[],
                counted: [&[]; 4],
                numbers: [&[]; 12],
            },
            Self::English => Phrases {
                days: &[("yesterday", -1), ("last night", -1), ("tomorrow", 1)],
                last: &["last"],
                next: &["next"],
                last_behind: &[],
                next_behind: &[],
                not_behind: &[
                    "the", "my", "your", "our", "his", "her", "their", "this", "these",
                ],
                week: &["week"],
                weekend: &["weekend"],
                month: &["month"],
                year: &["year"],
                weekdays: &[
                    "monday",
                    "tuesday",
                    "wednesday",
                    "thursday",
                    "friday",
                    "saturday",
                    "sunday",
                ],
                ago: &[("", "ago")],
                counted: [
                    &["day", "days"],
                    &["week", "weeks"],
                    &["month", "months"],
                    &["year", "years"],
                ],
                numbers: [
                    &["a", "an", "one"],
                    &["two"],
                    &["three"],
                    &["four"],
                    &["five"],
                    &["six"],
                    &["seven"],
                    &["eight"],
                    &["nine"],
                    &["ten"],
                    &["eleven"],
                    &["twelve"],
                ],
            },
            // `morgen` is left out, because it is also the morning.
            Self::German => Phrases {
                days: &[("gestern", -1), ("vorgestern", -2), ("ubermorgen", 2)],
                last: &[
                    "letzte",
                    "letzten",
                    "letztes",
                    "letzter",
                    "vergangene",
                    "vergangenen",
                    "vorige",
                    "vorigen",
                ],
                next: &[
                    "nachste",
                    "nachsten",
                    "nachstes",
                    "nachster",
                    "kommende",
                    "kommenden",
                ],
                last_behind: &[],
                next_behind: &[],
                not_behind: &[],
                week: &["woche"],
                weekend: &["wochenende"],
                month: &["monat"],
                year: &["jahr"],
                weekdays: &[
                    "montag",
                    "dienstag",
                    "mittwoch",
                    "donnerstag",
                    "freitag",
                    "samstag",
                    "sonntag",
                ],
                ago: &[("vor", "")],
                counted: [
                    &["tag", "tagen"],
                    &["woche", "wochen"],
                    &["monat", "monaten"],
                    &["jahr", "jahren"],
                ],
                numbers: [
                    &["einem", "einer"],
                    &["zwei"],
                    &["drei"],
                    &["vier"],
                    &["funf"],
                    &["sechs"],
                    &["sieben"],
                    &["acht"],
                    &["neun"],
                    &["zehn"],
                    &["elf"],
                    &["zwolf"],
                ],
            },
            // `mañana` is left out for the same reason.
            Self::Spanish => Phrases {
                days: &[("ayer", -1), ("anteayer", -2)],
                last: &["pasada", "pasado"],
                next: &["proxima", "proximo"],
                last_behind: &["pasada", "pasado"],
                next_behind: &["proxima", "proximo", "que viene"],
                not_behind: &[],
                week: &["semana"],
                weekend: &["fin de semana"],
                month: &["mes"],
                year: &["ano"],
                weekdays: &[
                    "lunes",
                    "martes",
                    "miercoles",
                    "jueves",
                    "viernes",
                    "sabado",
                    "domingo",
                ],
                ago: &[("hace", "")],
                counted: [
                    &["dia", "dias"],
                    &["semana", "semanas"],
                    &["mes", "meses"],
                    &["ano", "anos"],
                ],
                numbers: [
                    &["un", "una"],
                    &["dos"],
                    &["tres"],
                    &["cuatro"],
                    &["cinco"],
                    &["seis"],
                    &["siete"],
                    &["ocho"],
                    &["nueve"],
                    &["diez"],
                    &["once"],
                    &["doce"],
                ],
            },
            Self::French => Phrases {
                days: &[
                    ("avant hier", -2),
                    ("hier", -1),
                    ("apres demain", 2),
                    ("demain", 1),
                ],
                last: &[],
                next: &[],
                last_behind: &["dernier", "derniere", "passe", "passee"],
                next_behind: &["prochain", "prochaine"],
                not_behind: &[],
                week: &["semaine"],
                weekend: &["week end", "weekend"],
                month: &["mois"],
                year: &["annee", "an"],
                weekdays: &[
                    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche",
                ],
                ago: &[("il y a", "")],
                counted: [
                    &["jour", "jours"],
                    &["semaine", "semaines"],
                    &["mois"],
                    &["an", "ans"],
                ],
                numbers: [
                    &["un", "une"],
                    &["deux"],
                    &["trois"],
                    &["quatre"],
                    &["cinq"],
                    &["six"],
                    &["sept"],
                    &["huit"],
                    &["neuf"],
                    &["dix"],
                    &["onze"],
                    &["douze"],
                ],
            },
            Self::Italian => Phrases {
                days: &[
                    ("altro ieri", -2),
                    ("ieri", -1),
                    ("dopodomani", 2),
                    ("domani", 1),
                ],
                last: &["scorsa", "scorso"],
                next: &["prossima", "prossimo"],
                last_behind: &["scorsa", "scorso"],
                next_behind: &["prossima", "prossimo"],
                not_behind: &[],
                week: &["settimana"],
                weekend: &["fine settimana", "weekend"],
                month: &["mese"],
                year: &["anno"],
                weekdays: &[
                    "lunedi",
                    "martedi",
                    "mercoledi",
                    "giovedi",
                    "venerdi",
                    "sabato",
                    "domenica",
                ],
                ago: &[("", "fa")],
                counted: [
                    &["giorno", "giorni"],
                    &["settimana", "settimane"],
                    &["mese", "mesi"],
                    &["anno", "anni"],
                ],
                numbers: [
                    &["un", "una"],
                    &["due"],
                    &["tre"],
                    &["quattro"],
                    &["cinque"],
                    &["sei"],
                    &["sette"],
                    &["otto"],
                    &["nove"],
                    &["dieci"],
                    &["undici"],
                    &["dodici"],
                ],
            },
            // Weekdays have two words, one of which is also a number.
            Self::Portuguese => Phrases {
                days: &[("anteontem", -2), ("ontem", -1)],
                last: &["passada", "passado"],
                next: &["proxima", "proximo"],
                last_behind: &["passada", "passado"],
                next_behind: &["proxima", "proximo", "que vem"],
                not_behind: &[],
                week: &["semana"],
                weekend: &["fim de semana"],
                month: &["mes"],
                year: &["ano"],
                weekdays: &[],
                ago: &[("ha", ""), ("", "atras")],
                counted: [
                    &["dia", "dias"],
                    &["semana", "semanas"],
                    &["mes", "meses"],
                    &["ano", "anos"],
                ],
                numbers: [
                    &["um", "uma"],
                    &["dois", "duas"],
                    &["tres"],
                    &["quatro"],
                    &["cinco"],
                    &["seis"],
                    &["sete"],
                    &["oito"],
                    &["nove"],
                    &["dez"],
                    &["onze"],
                    &["doze"],
                ],
            },
            // `morgen` is left out, because it is also the morning.
            Self::Dutch => Phrases {
                days: &[("eergisteren", -2), ("gisteren", -1), ("overmorgen", 2)],
                last: &["vorige", "vorig", "afgelopen"],
                next: &["volgende", "volgend"],
                last_behind: &[],
                next_behind: &[],
                not_behind: &["de", "het"],
                week: &["week"],
                weekend: &["weekend"],
                month: &["maand"],
                year: &["jaar"],
                weekdays: &[
                    "maandag",
                    "dinsdag",
                    "woensdag",
                    "donderdag",
                    "vrijdag",
                    "zaterdag",
                    "zondag",
                ],
                ago: &[("", "geleden")],
                counted: [
                    &["dag", "dagen"],
                    &["week", "weken"],
                    &["maand", "maanden"],
                    &["jaar"],
                ],
                numbers: [
                    &["een"],
                    &["twee"],
                    &["drie"],
                    &["vier"],
                    &["vijf"],
                    &["zes"],
                    &["zeven"],
                    &["acht"],
                    &["negen"],
                    &["tien"],
                    &["elf"],
                    &["twaalf"],
                ],
            },
            Self::Danish => Phrases {
                days: &[
                    ("i forgars", -2),
                    ("i gar", -1),
                    ("i overmorgen", 2),
                    ("i morgen", 1),
                ],
                last: &["sidste"],
                next: &["næste"],
                last_behind: &[],
                next_behind: &[],
                not_behind: &["den", "det", "de"],
                week: &["uge"],
                weekend: &["weekend"],
                month: &["maned"],
                year: &["ar"],
                weekdays: &[],
                ago: &[("for", "siden")],
                counted: [
                    &["dag", "dage"],
                    &["uge", "uger"],
                    &["maned", "maneder"],
                    &["ar"],
                ],
                numbers: [
                    &["en", "et"],
                    &["to"],
                    &["tre"],
                    &["fire"],
                    &["fem"],
                    &["seks"],
                    &["syv"],
                    &["otte"],
                    &["ni"],
                    &["ti"],
                    &["elleve"],
                    &["tolv"],
                ],
            },
            Self::Norwegian => Phrases {
                days: &[
                    ("i forgars", -2),
                    ("i gar", -1),
                    ("i overmorgen", 2),
                    ("i morgen", 1),
                ],
                last: &["forrige"],
                next: &["neste"],
                last_behind: &[],
                next_behind: &[],
                not_behind: &["den", "det", "de"],
                week: &["uke"],
                weekend: &["helg"],
                month: &["maned"],
                year: &["ar"],
                weekdays: &[],
                ago: &[("for", "siden")],
                counted: [
                    &["dag", "dager"],
                    &["uke", "uker"],
                    &["maned", "maneder"],
                    &["ar"],
                ],
                numbers: [
                    &["en", "ett", "et"],
                    &["to"],
                    &["tre"],
                    &["fire"],
                    &["fem"],
                    &["seks"],
                    &["sju", "syv"],
                    &["atte"],
                    &["ni"],
                    &["ti"],
                    &["elleve"],
                    &["tolv"],
                ],
            },
            Self::Swedish => Phrases {
                days: &[
                    ("i forrgar", -2),
                    ("i gar", -1),
                    ("igar", -1),
                    ("i overmorgon", 2),
                    ("i morgon", 1),
                    ("imorgon", 1),
                ],
                last: &["forra"],
                next: &["nasta"],
                last_behind: &[],
                next_behind: &[],
                not_behind: &["den", "det", "de"],
                week: &["veckan", "vecka"],
                weekend: &["helgen", "helg"],
                month: &["manaden", "manad"],
                year: &["aret", "ar"],
                weekdays: &[],
                ago: &[("for", "sedan"), ("for", "sen")],
                counted: [
                    &["dag", "dagar"],
                    &["vecka", "veckor"],
                    &["manad", "manader"],
                    &["ar"],
                ],
                numbers: [
                    &["en", "ett"],
                    &["tva"],
                    &["tre"],
                    &["fyra"],
                    &["fem"],
                    &["sex"],
                    &["sju"],
                    &["atta"],
                    &["nio"],
                    &["tio"],
                    &["elva"],
                    &["tolv"],
                ],
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Weekend,
    Week,
    Month,
    Year,
    /// Days since Monday.
    Weekday(i32),
}

/// Everything in a text that means days without naming them, in the order of the text.
pub(crate) fn spoken(words: &[NameWord], languages: &[Language], today: Date) -> Vec<Spoken> {
    let phrases: Vec<Phrases> = languages
        .iter()
        .map(|language| language.phrases())
        .collect();
    let mut found = Vec::new();
    let mut place = 0;
    while place < words.len() {
        let reader = Reader {
            words,
            place,
            today,
        };
        match phrases.iter().find_map(|phrases| reader.read(phrases)) {
            Some((count, first, last)) => {
                found.push(Spoken {
                    place: words[place].start..words[place + count - 1].end,
                    first,
                    last,
                });
                place += count;
            }
            None => place += 1,
        }
    }
    found
}

struct Reader<'a> {
    words: &'a [NameWord],
    /// The word that is looked at.
    place: usize,
    today: Date,
}

/// The number of words read, the first and the last day.
type Read = Option<(usize, Date, Date)>;

impl Reader<'_> {
    fn read(&self, phrases: &Phrases) -> Read {
        self.day(phrases)
            .or_else(|| self.beside(phrases))
            .or_else(|| self.ago(phrases))
    }

    /// The number of words of the phrase, if it stands this many words further on.
    fn phrase(&self, distance: usize, phrase: &str) -> Option<usize> {
        // Asked for every word of every turn, and nearly always the answer is no.
        let first = self.words.get(self.place + distance);
        if !phrase.is_empty() && !phrase.starts_with(&first?.text) {
            return None;
        }
        let mut count = 0;
        for expected in phrase.split_ascii_whitespace() {
            if self.words.get(self.place + distance + count)?.text != expected {
                return None;
            }
            count += 1;
        }
        Some(count)
    }

    fn any(&self, distance: usize, phrases: &[&str]) -> Option<usize> {
        phrases
            .iter()
            .find_map(|phrase| self.phrase(distance, phrase))
    }

    fn follows(&self, words: &[&str]) -> bool {
        let before = self
            .place
            .checked_sub(1)
            .map(|before| self.words[before].text.as_str());
        before.is_some_and(|before| words.contains(&before))
    }

    fn day(&self, phrases: &Phrases) -> Read {
        let (count, distance) = phrases
            .days
            .iter()
            .find_map(|(phrase, distance)| Some((self.phrase(0, phrase)?, *distance)))?;
        let day = self.away(distance)?;
        Some((count, day, day))
    }

    fn away(&self, days: i32) -> Option<Date> {
        self.today.checked_add(days.days()).ok()
    }

    /// `last week`, `la semana pasada`.
    fn beside(&self, phrases: &Phrases) -> Read {
        for (before, behind, direction) in [
            (phrases.last, phrases.last_behind, -1),
            (phrases.next, phrases.next_behind, 1),
        ] {
            if let Some(count) = self.any(0, before)
                && let Some((more, unit)) = self.unit(count, phrases)
                && !self.is_qualified(count + more)
                && !self.follows(phrases.not_behind)
            {
                let (first, last) = self.neighbour(unit, direction)?;
                return Some((count + more, first, last));
            }
            if !behind.is_empty()
                && let Some((count, unit)) = self.unit(0, phrases)
                && let Some(more) = self.any(count, behind)
                && !self.follows(phrases.not_behind)
            {
                let (first, last) = self.neighbour(unit, direction)?;
                return Some((count + more, first, last));
            }
        }
        None
    }

    /// `last week of June`, `last weekend before the trip`: not counted from today.
    fn is_qualified(&self, distance: usize) -> bool {
        self.any(distance, &["of", "before", "after", "in", "vor", "im"])
            .is_some()
    }

    fn unit(&self, distance: usize, phrases: &Phrases) -> Option<(usize, Unit)> {
        // Weekends first, because `fin de semana` ends with a week.
        for (names, unit) in [
            (phrases.weekend, Unit::Weekend),
            (phrases.week, Unit::Week),
            (phrases.month, Unit::Month),
            (phrases.year, Unit::Year),
        ] {
            if let Some(count) = self.any(distance, names) {
                return Some((count, unit));
            }
        }
        let mut days = (0..).zip(phrases.weekdays);
        days.find_map(|(day, name)| Some((self.phrase(distance, name)?, Unit::Weekday(day))))
    }

    fn neighbour(&self, unit: Unit, direction: i32) -> Option<(Date, Date)> {
        let today = i32::from(self.today.weekday().to_monday_zero_offset());
        let is_past = direction < 0;
        match unit {
            // Said on a Tuesday, some mean the seven days before and some the week that ended on Sunday.
            Unit::Week if is_past => Some((self.away(-today - 7)?, self.away(-1)?)),
            Unit::Week => Some((self.away(7 - today)?, self.away(13 - today)?)),
            // On a weekend the last one can be the one before or yesterday, and the next one is never clear.
            Unit::Weekend if is_past && today < 5 => {
                Some((self.away(-today - 2)?, self.away(-today - 1)?))
            }
            Unit::Weekend => None,
            Unit::Month => {
                let month = self
                    .today
                    .first_of_month()
                    .checked_add(direction.months())
                    .ok()?;
                Some((month, month.last_of_month()))
            }
            Unit::Year => {
                let year = self.today.checked_add(direction.years()).ok()?;
                Some((year.first_of_year(), year.last_of_year()))
            }
            // Clear only when the nearest such day is in the other week as well.
            Unit::Weekday(day) => {
                let is_clear = if is_past { day >= today } else { day <= today };
                let date = self.away(day - today + 7 * direction)?;
                is_clear.then_some((date, date))
            }
        }
    }

    /// `two weeks ago`, `vor zwei Wochen`.
    fn ago(&self, phrases: &Phrases) -> Read {
        phrases.ago.iter().find_map(|(before, behind)| {
            let start = self.phrase(0, before)?;
            let number = self.number(start, phrases)?;
            let unit = phrases
                .counted
                .iter()
                .position(|names| self.any(start + 1, names).is_some())?;
            let count = start + 2 + self.phrase(start + 2, behind)?;
            let around = |days: Option<i32>, more_or_less: i32| {
                let days = days?;
                Some((
                    self.away(-days - more_or_less)?,
                    self.away(more_or_less - days)?,
                ))
            };
            // Nobody counts the days of what is weeks away.
            let (first, last) = match unit {
                0 => around(Some(number), 0),
                1 => around(number.checked_mul(7), 3),
                2 => around(number.checked_mul(30), 15),
                _ => {
                    let year = self.today.checked_sub(number.years()).ok()?;
                    Some((year.first_of_year(), year.last_of_year()))
                }
            }?;
            Some((count, first, last))
        })
    }

    fn number(&self, distance: usize, phrases: &Phrases) -> Option<i32> {
        let word = self.words.get(self.place + distance)?.text.as_str();
        let mut named = (1..).zip(phrases.numbers);
        named
            .find(|(_, names)| names.contains(&word))
            .map(|(number, _)| number)
            .or_else(|| word.parse().ok())
            .filter(|number| (1..1000).contains(number))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::super::name_words;
    use super::*;

    /// What a text means, written on Wednesday, 13 April 2022.
    fn meant(text: &str, language: Language) -> Vec<String> {
        let found = spoken(&name_words(text), &[language], date(2022, 4, 13));
        found
            .into_iter()
            .map(|found| format!("{}: {} {}", &text[found.place], found.first, found.last))
            .collect()
    }

    #[test]
    fn days_are_counted_from_the_day_of_the_text() {
        for (text, expected) in [
            ("I saw her yesterday!", "yesterday: 2022-04-12 2022-04-12"),
            (
                "Slept badly last night.",
                "last night: 2022-04-12 2022-04-12",
            ),
            (
                "Fixed the roof last week",
                "last week: 2022-04-04 2022-04-12",
            ),
            (
                "Last weekend was fun",
                "Last weekend: 2022-04-09 2022-04-10",
            ),
            ("We move next month.", "next month: 2022-05-01 2022-05-31"),
            ("since last year", "last year: 2021-01-01 2021-12-31"),
            ("two weeks ago", "two weeks ago: 2022-03-27 2022-04-02"),
            ("about 3 days ago", "3 days ago: 2022-04-10 2022-04-10"),
            ("a year ago", "a year ago: 2021-01-01 2021-12-31"),
            (
                "Came home last Friday",
                "last Friday: 2022-04-08 2022-04-08",
            ),
            ("See you next Monday", "next Monday: 2022-04-18 2022-04-18"),
            ("next week", "next week: 2022-04-18 2022-04-24"),
        ] {
            assert_eq!(meant(text, Language::English), [expected], "{text}");
        }
    }

    #[test]
    fn what_can_mean_two_things_is_left_alone() {
        for text in [
            // This Friday or the one after; this Monday or the one before.
            "next Friday",
            "last Monday",
            "next weekend",
            "over the last week",
            "the next month was hard",
            "my last year of school",
            "last week of June",
            "last weekend before the trip",
            "done in two weeks",
            "years ago",
            "0 days ago",
            "9999999999 years ago",
            "last",
            "",
        ] {
            assert_eq!(
                meant(text, Language::English),
                Vec::<String>::new(),
                "{text}"
            );
        }
        assert!(meant("Guten Morgen", Language::German).is_empty());
        assert!(meant("yesterday", Language::German).is_empty());
    }

    #[test]
    fn every_language_has_its_phrases() {
        let (day, week, weeks) = (
            "2022-04-12 2022-04-12",
            "2022-04-04 2022-04-12",
            "2022-03-27 2022-04-02",
        );
        for (language, texts) in [
            (
                Language::English,
                ["yesterday", "last week", "two weeks ago"],
            ),
            (
                Language::German,
                ["gestern", "letzte Woche", "vor zwei Wochen"],
            ),
            (
                Language::Spanish,
                ["ayer", "semana pasada", "hace dos semanas"],
            ),
            (
                Language::French,
                ["hier", "semaine dernière", "il y a deux semaines"],
            ),
            (
                Language::Italian,
                ["ieri", "settimana scorsa", "due settimane fa"],
            ),
            (
                Language::Portuguese,
                ["ontem", "semana passada", "há duas semanas"],
            ),
            (
                Language::Dutch,
                ["gisteren", "vorige week", "twee weken geleden"],
            ),
            (
                Language::Danish,
                ["i går", "sidste uge", "for to uger siden"],
            ),
            (
                Language::Norwegian,
                ["i går", "forrige uke", "for to uker siden"],
            ),
            (
                Language::Swedish,
                ["i går", "förra veckan", "för två veckor sedan"],
            ),
        ] {
            for (text, expected) in texts.into_iter().zip([day, week, weeks]) {
                let found = meant(text, language);
                assert_eq!(found, [format!("{text}: {expected}")], "{language:?}");
            }
            assert!(matches!(language.phrases().weekdays.len(), 0 | 7));
        }
        assert_eq!(
            meant("el lunes pasado y el viernes pasado", Language::Spanish),
            ["viernes pasado: 2022-04-08 2022-04-08"]
        );
        assert_eq!(
            meant("el fin de semana pasado", Language::Spanish),
            ["fin de semana pasado: 2022-04-09 2022-04-10"]
        );
    }
}
