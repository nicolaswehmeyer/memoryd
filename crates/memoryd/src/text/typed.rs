//! Words as they are written, for a search while somebody types: folded, but not stemmed.

use super::fold::other_spelling;
use super::token::{Token, TokenKind, tokens};
use super::{Language, pairs, push};

/// Words of a query that are looked at, and the longest title that is found as a whole.
const MOST_WORDS: usize = 12;
/// In front of every word of a whole title. The tokenizer takes everything outside of ASCII for a letter, and no word has
/// this one.
const TITLE: char = '¦';

/// The words of some texts.
pub(crate) fn index_spelled<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for text in texts {
        for token in tokens(text) {
            if token.kind == TokenKind::Cjk {
                for pair in pairs(&token.text) {
                    push(&mut out, pair);
                }
                if let Some((last, _)) = token.text.char_indices().next_back() {
                    push(&mut out, &token.text[last..]);
                }
                continue;
            }
            push(&mut out, &token.text);
            if let Some(name) = with_sign(text, &token) {
                push(&mut out, &name);
            }
        }
    }
    out
}

/// The words of a title, and all of them as one entry, so that a title is found that has just these.
pub(crate) fn index_title(title: &str) -> String {
    let mut out = index_spelled([title]);
    if let Some(whole) = whole(title, spelled) {
        push(&mut out, &whole);
    }
    out
}

/// `None` for a text without words or with too many.
fn whole(text: &str, word: impl Fn(&str, &Token<'_>) -> String) -> Option<String> {
    let mut entry = String::new();
    for (index, token) in tokens(text).enumerate() {
        if index == MOST_WORDS {
            return None;
        }
        entry.push(TITLE);
        entry.push_str(&word(text, &token));
    }
    (!entry.is_empty()).then_some(entry)
}

fn spelled(text: &str, token: &Token<'_>) -> String {
    with_sign(text, token).unwrap_or_else(|| token.text.to_string())
}

/// `C++` and `C#`, which are other things than `C`. The signs are written wide, because the tokenizer drops those of ASCII.
fn with_sign(text: &str, token: &Token<'_>) -> Option<String> {
    let rest = &text[token.end..];
    let (sign, rest) = if let Some(rest) = rest.strip_prefix("++") {
        ("＋＋", rest)
    } else {
        ("＃", rest.strip_prefix('#')?)
    };
    // `issue#12` is something else.
    let ends = !rest.starts_with(|c: char| c.is_alphanumeric());
    ends.then(|| format!("{}{sign}", token.text))
}

/// What somebody has typed so far.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Typed {
    /// All of these are needed.
    pub(crate) starts: Vec<Start>,
    /// A single letter or digit at the end, which can become anything. What has it as a word comes first.
    pub(crate) last: Option<Start>,
    /// The entries of a title that is just this.
    pub(crate) titles: Vec<String>,
}

/// A word, or the start of one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Start {
    /// More than one when it may be written in another way.
    spellings: Vec<String>,
    is_whole: bool,
}

impl Typed {
    pub(crate) fn new(text: &str, languages: &[Language]) -> Self {
        let has_umlauts = languages.contains(&Language::German);
        let other = |token: &Token<'_>| {
            let written = &text[token.start..token.end];
            other_spelling(written, &token.text).filter(|_| has_umlauts)
        };
        let mut starts = Vec::new();
        let mut ends_with_single = false;
        for token in tokens(text) {
            if starts.len() >= MOST_WORDS {
                ends_with_single = false;
                break;
            }
            let is_single = token.text.chars().nth(1).is_none();
            if token.kind == TokenKind::Cjk {
                ends_with_single = false;
                if is_single {
                    starts.push(Start::of(token.text.into_owned()));
                } else {
                    starts.extend(pairs(&token.text).map(|pair| Start::of(pair.to_owned())));
                }
                continue;
            }
            let word = spelled(text, &token);
            // Everything has a word that starts with this letter, and finding them all would take long.
            let is_whole = is_single && word == token.text;
            ends_with_single = is_whole;
            let mut spellings = vec![word];
            spellings.extend(other(&token));
            starts.push(Start {
                spellings,
                is_whole,
            });
        }
        // On its own it is all there is.
        let last = if ends_with_single && starts.len() > 1 {
            starts.pop()
        } else {
            None
        };
        let mut titles: Vec<String> = whole(text, spelled).into_iter().collect();
        titles.extend(
            whole(text, |text, token| {
                other(token).unwrap_or_else(|| spelled(text, token))
            })
            .filter(|title| !titles.contains(title)),
        );
        Self {
            starts,
            last,
            titles,
        }
    }
}

impl Start {
    fn of(word: String) -> Self {
        Self {
            spellings: vec![word],
            is_whole: false,
        }
    }

    /// The FTS5 expression for the word in full.
    pub(crate) fn in_full(&self) -> String {
        self.expression("")
    }

    /// The FTS5 expression for all it can stand for.
    pub(crate) fn start(&self) -> String {
        self.expression(if self.is_whole { "" } else { " *" })
    }

    fn expression(&self, after: &str) -> String {
        let spellings = self.spellings.iter();
        let spellings: Vec<_> = spellings.map(|word| format!("\"{word}\"{after}")).collect();
        format!("({})", spellings.join(" OR "))
    }

    /// Whether one of the words of a text, as [`index_spelled`] has them, is what it can stand for.
    pub(crate) fn is_in(&self, words: &str) -> bool {
        words.split(' ').any(|word| {
            self.spellings.iter().any(|spelling| {
                word == spelling || (!self.is_whole && word.starts_with(spelling.as_str()))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> (Vec<String>, Option<String>) {
        let typed = Typed::new(text, &[Language::German]);
        let starts = typed.starts.iter().map(Start::start).collect();
        (starts, typed.last.map(|last| last.start()))
    }

    #[test]
    fn a_letter_at_the_end_is_not_needed() {
        let start = |word: &str| format!("(\"{word}\" *)");
        let whole = |word: &str| format!("(\"{word}\")");
        assert_eq!(typed("plan b"), (vec![start("plan")], Some(whole("b"))));
        assert_eq!(
            typed("plan b re"),
            (vec![start("plan"), whole("b"), start("re")], None)
        );
        assert_eq!(typed("b"), (vec![whole("b")], None));
        assert_eq!(typed("C++ 7"), (vec![start("c＋＋")], Some(whole("7"))));
        assert_eq!(
            typed("c# a#b"),
            (vec![start("c＃"), whole("a")], Some(whole("b")))
        );
        assert_eq!(typed(" *()"), (vec![], None));
    }

    #[test]
    fn umlauts_can_be_typed_as_two_letters() {
        let both = |a: &str, b: &str| vec![format!("(\"{a}\" * OR \"{b}\" *)")];
        assert_eq!(typed("muell").0, both("muell", "mull"));
        assert_eq!(typed("Müll").0, both("mull", "muell"));
        let english = Typed::new("muell", &[Language::English]);
        assert_eq!(english.starts[0].spellings, ["muell"]);
    }

    #[test]
    fn a_title_is_indexed_as_a_whole_too() {
        assert_eq!(index_title("Harbour Fair"), "harbour fair ¦harbour¦fair");
        assert_eq!(Typed::new("harbour fair", &[]).titles, ["¦harbour¦fair"]);
        assert_eq!(index_title("C++"), "c c＋＋ ¦c＋＋");
        assert_eq!(index_title("東京都"), "東京 京都 都 ¦東京都");
        let long = "one ".repeat(13);
        assert_eq!(index_title(&long), long.trim());
        assert_eq!(index_title("…"), "");
    }
}
