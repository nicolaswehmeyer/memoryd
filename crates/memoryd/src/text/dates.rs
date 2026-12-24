//! Which days a question is about, where it says so.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::Offset;

use super::spoken::Spoken;
use super::{Language, name_words, spoken};
use crate::Timestamp;

const MILLIS_PER_DAY: i64 = 86_400_000;
/// Between the parts of a date, as in `8 de junio de 2026` or `the 3rd of June`.
const FILLERS: [&str; 6] = ["of", "the", "de", "del", "den", "di"];
/// Names of months that are ordinary words as well. They need a number beside them, or one of [`BEFORE_MONTH`] in front.
const AMBIGUOUS: [&str; 3] = ["may", "march", "mars"];
const BEFORE_MONTH: [&str; 9] = [
    "in", "of", "last", "since", "during", "until", "by", "en", "early",
];

/// The day of a time in milliseconds, in UTC.
pub(crate) fn date(millis: i64) -> Option<Date> {
    let time = jiff::Timestamp::from_millisecond(millis).ok()?;
    Some(Offset::UTC.to_datetime(time).date())
}

/// The distinct dates as people write them: a day with its month and year, or the months or the year that a longer time
/// touches, with the names of the months in each of the languages.
pub(super) fn written(spoken: &[Spoken], languages: &[Language]) -> BTreeSet<String> {
    let mut written = BTreeSet::new();
    for Spoken { first, last, .. } in spoken {
        if first.month() == 1 && last.month() == 12 && first.year() == last.year() {
            written.insert(first.year().to_string());
            continue;
        }
        let mut month = first.first_of_month();
        while month <= *last {
            let index = usize::from(month.month().unsigned_abs()) - 1;
            for name in languages
                .iter()
                .filter_map(|language| language.months().nth(index))
            {
                let year = month.year();
                written.insert(if first == last {
                    format!("{} {name} {year}", first.day())
                } else {
                    format!("{name} {year}")
                });
            }
            let Ok(next) = month.checked_add(1.month()) else {
                break;
            };
            month = next;
        }
    }
    written
}

pub(crate) fn day_of(time: Timestamp) -> i64 {
    time.as_millis().div_euclid(MILLIS_PER_DAY)
}

/// The days from the first to the last one the text names, as days since 1970. `None` when it names none.
///
/// Understood are dates such as `2026-06-08`, months with or without a day and a year, years, and times counted from now
/// such as `three weeks ago`, all in the languages given. A month without a year is the latest one that has begun.
pub(crate) fn days_meant(
    text: &str,
    languages: &[Language],
    now: Timestamp,
) -> Option<RangeInclusive<i64>> {
    let today = date(now.as_millis())?;
    let words = name_words(text);
    let texts: Vec<String> = words.iter().map(|word| word.text.clone()).collect();
    let reader = Reader {
        words: &texts,
        languages,
        today,
    };
    let named = (0..texts.len()).filter_map(|at| reader.at(at));
    let counted = spoken(&words, languages, today).into_iter();
    let (first, last) = named
        .chain(counted.map(|spoken| (spoken.first, spoken.last)))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
    Some(day_number(first)..=day_number(last))
}

fn day_number(date: Date) -> i64 {
    let start = Offset::UTC.to_timestamp(date.at(0, 0, 0, 0));
    start.map_or(0, |start| start.as_millisecond().div_euclid(MILLIS_PER_DAY))
}

struct Reader<'a> {
    words: &'a [String],
    languages: &'a [Language],
    today: Date,
}

impl Reader<'_> {
    /// The days named by the word at this place and those around it.
    fn at(&self, at: usize) -> Option<(Date, Date)> {
        let word = self.words[at].as_str();
        if let Some(month) = self.month(word) {
            return self.around_month(at, month);
        }
        if let Some(year) = self.year(at) {
            return self.around_year(at, year);
        }
        None
    }

    fn word(&self, at: Option<usize>) -> Option<&str> {
        Some(self.words.get(at?)?.as_str())
    }

    fn month(&self, word: &str) -> Option<i8> {
        let mut months = self.languages.iter().map(|language| language.months());
        months
            .find_map(|mut months| months.position(|name| name == word))
            .and_then(|index| i8::try_from(index + 1).ok())
    }

    /// A year that has begun. Later numbers of four digits are more likely something else.
    fn year(&self, at: usize) -> Option<i16> {
        let word = self.words.get(at).filter(|word| word.len() == 4)?;
        let year = word.parse().ok()?;
        (1970..=self.today.year()).contains(&year).then_some(year)
    }

    /// `8`, `8th` or `08`.
    fn day(&self, at: Option<usize>) -> Option<i8> {
        let word = self.word(at)?;
        let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let day = digits.parse().ok().filter(|day| (1..=31).contains(day))?;
        (digits.len() <= 2 && word.len() - digits.len() <= 2).then_some(day)
    }

    /// The next place in one direction, over a word that only connects.
    fn next(&self, at: usize, step: isize) -> Option<usize> {
        let next = at.checked_add_signed(step)?;
        if FILLERS.contains(&self.word(Some(next))?) {
            return next.checked_add_signed(step);
        }
        Some(next)
    }

    fn around_month(&self, at: usize, month: i8) -> Option<(Date, Date)> {
        let (before, after) = (self.next(at, -1), self.next(at, 1));
        let day_after = self.day(after);
        let day = self.day(before).or(day_after);
        let behind = if day_after.is_some() {
            after.and_then(|after| self.next(after, 1))
        } else {
            after
        };
        let year = behind.and_then(|at| self.year(at));
        let is_introduced = at > 0 && BEFORE_MONTH.contains(&self.words[at - 1].as_str());
        let is_ambiguous = AMBIGUOUS.contains(&self.words[at].as_str());
        if is_ambiguous && day.is_none() && year.is_none() && !is_introduced {
            return None;
        }
        let year = year.unwrap_or_else(|| {
            let has_begun = month <= self.today.month();
            self.today.year() - i16::from(!has_begun)
        });
        span(year, month, day)
    }

    fn around_year(&self, at: usize, year: i16) -> Option<(Date, Date)> {
        let two_digits = |at: usize| {
            self.words
                .get(at)
                .filter(|word| word.len() == 2)?
                .parse()
                .ok()
        };
        if let Some(month @ 1..=12) = two_digits(at + 1) {
            return span(year, month, two_digits(at + 2));
        }
        // A year behind a month belongs to it.
        let mut before = self.words[..at].iter().rev().take(3);
        if before.any(|word| self.month(word).is_some()) {
            return None;
        }
        span_of_year(year)
    }
}

/// A day, or a whole month without one.
fn span(year: i16, month: i8, day: Option<i8>) -> Option<(Date, Date)> {
    let first = Date::new(year, month, day.unwrap_or(1)).ok()?;
    let last = if day.is_some() {
        first
    } else {
        first.last_of_month()
    };
    Some((first, last))
}

fn span_of_year(year: i16) -> Option<(Date, Date)> {
    Some((Date::new(year, 1, 1).ok()?, Date::new(year, 12, 31).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// First and last day, for a question asked on Wednesday, 10 May 2023.
    fn meant(text: &str, languages: &[Language]) -> Option<String> {
        let now = "2023-05-10T09:00:00Z".parse().unwrap();
        let days = days_meant(text, languages, now)?;
        let date = |day: &i64| {
            let time = Timestamp::from_millis(day * MILLIS_PER_DAY).unwrap();
            time.to_string()[..10].to_owned()
        };
        Some(format!("{} {}", date(days.start()), date(days.end())))
    }

    #[test]
    fn dates_are_understood() {
        for (text, days) in [
            ("What happened on 2022-08-14?", "2022-08-14 2022-08-14"),
            ("the notes of 2022-08", "2022-08-01 2022-08-31"),
            ("Who came on 9 June, 2022?", "2022-06-09 2022-06-09"),
            ("on March 3rd 2021", "2021-03-03 2021-03-03"),
            ("the 3rd of June 2022", "2022-06-03 2022-06-03"),
            ("What did we do in August?", "2022-08-01 2022-08-31"),
            ("What did we do in May?", "2023-05-01 2023-05-31"),
            ("trips in 2021", "2021-01-01 2021-12-31"),
            ("between 5 April and 2 May", "2023-04-05 2023-05-02"),
            ("the leap day, 29 February 2020", "2020-02-29 2020-02-29"),
        ] {
            let found = meant(text, &[Language::English]);
            assert_eq!(found.as_deref(), Some(days), "{text}");
        }
    }

    #[test]
    fn times_counted_from_now_are_understood() {
        for (text, days) in [
            ("What did I buy yesterday?", "2023-05-09 2023-05-09"),
            ("the event two weeks ago", "2023-04-23 2023-04-29"),
            ("a month ago", "2023-03-26 2023-04-25"),
            ("Where was I last month?", "2023-04-01 2023-04-30"),
            ("last year", "2022-01-01 2022-12-31"),
        ] {
            let found = meant(text, &[Language::English]);
            assert_eq!(found.as_deref(), Some(days), "{text}");
            assert_eq!(meant(text, &[Language::German]), None, "{text}");
        }
    }

    #[test]
    fn months_are_known_in_every_language() {
        for (text, language) in [
            ("am 8. März 2022", Language::German),
            ("el 8 de marzo de 2022", Language::Spanish),
            ("le 8 mars 2022", Language::French),
            ("8 mars 2022", Language::Norwegian),
        ] {
            let found = meant(text, &[language]);
            assert_eq!(found.as_deref(), Some("2022-03-08 2022-03-08"), "{text}");
        }
        for language in Language::ALL {
            assert_eq!(language.months().count(), 12, "{language:?}");
        }
    }

    #[test]
    fn other_words_and_numbers_are_no_dates() {
        for text in [
            "What may I eat?",
            "the march to the pier",
            "room 2031 and 1040 degrees",
            "31 February 2022",
            "long ago",
            "99999999999999999999 years ago",
            "9223372036854775807 days ago",
            "last",
            "ago",
            "",
        ] {
            assert_eq!(meant(text, &[Language::English]), None, "{text}");
        }
        assert_eq!(
            meant("in May 2022", &[]),
            Some("2022-01-01 2022-12-31".to_owned())
        );
    }
}
