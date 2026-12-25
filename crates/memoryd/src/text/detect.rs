//! Which language a text is written in, told by its stop words, its letters and the endings of its words.
//!
//! A wrong guess must not hide anything: every word of a text is found by the same word of a query, whatever language the
//! text was taken for. The guess only decides which other forms are found as well. A text is taken for a language when that
//! is clear:
//!
//! - A stop word counts 2 for every language that has it, or 1 with a capital, when it may be part of a name. At the start of
//!   a sentence it is most likely none, so it counts 1 more if there is another sign of the language. A letter that only some
//!   languages have counts like a stop word, and an ending 1. A capital after a German stop word counts 1, because only
//!   German has it for every noun.
//!   Letters that no language with a stemmer has count for plain words.
//! - The language with the most needs [`CLEAR`] points, and as many more than any other one.
//!
//! What is not clear is taken for the language of what comes before it in the same source. Without that it counts as
//! English when nothing speaks for another language, and else as [plain](Tongue::Plain).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::LazyLock;

use super::Language;
use super::fold::{fold, is_latin};
use super::token::JOINERS;

/// Points that a language needs, and that it needs more than every other one.
const CLEAR: u32 = 2;
/// The points of a sentence in another language than the rest of the text.
const CLEAR_SENTENCE: u32 = 6;
/// A shorter word has no ending worth looking for.
const MIN_ENDING_CHARS: usize = 7;
/// Longer words are none of those that tell something.
const MAX_WORD_BYTES: usize = 32;

/// How a text is turned into words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tongue {
    /// As they are written: in a language without a stemmer, or in one that is not clear.
    Plain,
    In(Language),
}

/// A set of [`Tongue`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tongues(u16);

impl Tongue {
    const COUNT: usize = Language::ALL.len() + 1;

    /// Part of the file format, see [`Written::code`].
    fn index(self) -> usize {
        match self {
            Self::Plain => 0,
            Self::In(language) => language as usize + 1,
        }
    }

    fn all() -> impl Iterator<Item = Self> + Clone {
        std::iter::once(Self::Plain).chain(Language::ALL.map(Self::In))
    }

    pub(crate) fn language(self) -> Option<Language> {
        match self {
            Self::Plain => None,
            Self::In(language) => Some(language),
        }
    }

    /// In front of every word of the index, so that the stem of one language is never taken for that of another one.
    /// English has none.
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Plain => "=",
            Self::In(Language::Danish) => "da~",
            Self::In(Language::Dutch) => "nl~",
            Self::In(Language::French) => "fr~",
            Self::In(Language::German) => "de~",
            Self::In(Language::Italian) => "it~",
            Self::In(Language::Norwegian) => "no~",
            Self::In(Language::Portuguese) => "pt~",
            Self::In(Language::Spanish) => "es~",
            Self::In(Language::Swedish) => "sv~",
            Self::In(Language::English | Language::Automatic) => "",
        }
    }

    pub(crate) fn joins_words(self) -> bool {
        self.language().is_some_and(Language::joins_words)
    }

    pub(super) fn is_stop_word(self, word: &str) -> bool {
        self.language()
            .is_some_and(|language| language.is_stop_word(word))
    }
}

impl Tongues {
    pub(crate) fn insert(&mut self, tongue: Tongue) {
        self.0 |= 1 << tongue.index();
    }

    pub(crate) fn contains(self, tongue: Tongue) -> bool {
        self.0 & (1 << tongue.index()) != 0
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// In a fixed order.
    pub(crate) fn iter(self) -> impl Iterator<Item = Tongue> + Clone {
        Tongue::all().filter(move |tongue| self.contains(*tongue))
    }

    pub(crate) fn languages(self) -> Vec<Language> {
        self.iter().filter_map(Tongue::language).collect()
    }

    fn is_one(self) -> bool {
        self.0.count_ones() == 1
    }
}

impl FromIterator<Tongue> for Tongues {
    fn from_iter<T: IntoIterator<Item = Tongue>>(tongues: T) -> Self {
        let mut all = Self::default();
        for tongue in tongues {
            all.insert(tongue);
        }
        all
    }
}

/// What the languages of a store are set to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    candidates: Tongues,
    /// For what does not tell its language.
    base: Tongue,
    is_automatic: bool,
}

impl Choice {
    /// With [`Language::Automatic`] every language and [plain](Tongue::Plain) words, else only these languages. The first one
    /// then stands for what does not tell its language.
    pub(crate) fn new(languages: &[Language]) -> Self {
        if languages.contains(&Language::Automatic) {
            return Self {
                candidates: Tongue::all().collect(),
                base: Tongue::In(Language::English),
                is_automatic: true,
            };
        }
        let base = languages.first();
        let base = base.map_or(Tongue::Plain, |language| Tongue::In(*language));
        let mut candidates: Tongues = languages.iter().copied().map(Tongue::In).collect();
        candidates.insert(base);
        Self {
            candidates,
            base,
            is_automatic: false,
        }
    }

    /// Whether a text has to be read to know how it is written.
    pub(crate) fn has_alternatives(self) -> bool {
        !self.candidates.is_one()
    }

    /// Of a passage that nothing is noted about.
    pub(crate) fn base(self) -> Written {
        Written::only(self.base)
    }

    /// How the texts of a passage are written. `before` is asked for the tongue of what comes before it.
    pub(crate) fn written<E>(
        self,
        texts: &[&str],
        before: impl FnOnce() -> Result<Option<Tongue>, E>,
    ) -> Result<Written, E> {
        let mut signs = Signs::default();
        for text in texts {
            signs.read(text);
        }
        signs.keep(self.candidates);
        let main = match signs.clear(CLEAR) {
            Some(tongue) => tongue,
            None => match before()? {
                Some(tongue) => tongue,
                None if self.is_automatic && signs.are_foreign() => Tongue::Plain,
                None => self.base,
            },
        };
        let mut written = Written::only(main);
        // A sentence has no more points than the whole text, so most texts need no second look.
        let others = Tongue::all()
            .filter(|tongue| *tongue != main && signs.points[tongue.index()] >= CLEAR_SENTENCE);
        let candidates = Written {
            main,
            all: others.chain([main]).collect(),
        };
        if !candidates.all.is_one() {
            for sentence in texts.iter().flat_map(|text| sentences(text)) {
                written.all.insert(candidates.of_sentence(sentence));
            }
        }
        Ok(written)
    }
}

/// How a passage is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// The tongue of every sentence that is not clearly in another one.
    pub(crate) main: Tongue,
    /// With the main one.
    pub(crate) all: Tongues,
}

impl Written {
    pub(crate) fn only(main: Tongue) -> Self {
        Self {
            main,
            all: std::iter::once(main).collect(),
        }
    }

    /// As a number for the file.
    pub(crate) fn code(self) -> i64 {
        (i64::from(self.all.0) << 4) | self.main.index() as i64
    }

    pub(crate) fn from_code(code: i64) -> Option<Self> {
        let main = Tongue::all().nth(usize::try_from(code & 15).ok()?)?;
        let all = Tongues(u16::try_from(code >> 4).ok()?);
        (all.contains(main) && all.0 < 1 << Tongue::COUNT).then_some(Self { main, all })
    }

    /// Calls `each` with the parts of a text and the tongue of each.
    pub(super) fn parts<'a>(self, text: &'a str, mut each: impl FnMut(&'a str, Tongue)) {
        if self.all.is_one() {
            return each(text, self.main);
        }
        for sentence in sentences(text) {
            each(sentence, self.of_sentence(sentence));
        }
    }

    fn of_sentence(self, sentence: &str) -> Tongue {
        let mut signs = Signs::default();
        signs.read(sentence);
        signs.keep(self.all);
        signs.clear(CLEAR_SENTENCE).unwrap_or(self.main)
    }
}

/// Whether an English text is taken for another language, because the store has only that one.
pub(super) fn is_rather_english(text: &str, tongue: Tongue) -> bool {
    let mut signs = Signs::default();
    signs.read(text);
    let of = |tongue: Tongue| signs.points[tongue.index()];
    of(Tongue::In(Language::English)) > of(tongue)
}

/// The tongues that a query can be in, of those there are in a store: all of them when it does not tell.
pub(crate) fn asked_in(query: &str, present: Tongues) -> Tongues {
    if present.is_one() {
        return present;
    }
    let mut signs = Signs::default();
    signs.read(query);
    signs.keep(present);
    match signs.clear(CLEAR) {
        Some(tongue) => std::iter::once(tongue).collect(),
        None => present,
    }
}

/// Lines and sentences together with what separates them. No word goes beyond the end of one.
fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let bytes = rest.as_bytes();
        let ends = |place: &usize| match bytes[*place] {
            b'\n' => true,
            b' ' => *place > 0 && matches!(bytes[*place - 1], b'.' | b'!' | b'?' | b':'),
            _ => false,
        };
        let end = (0..bytes.len()).find(ends);
        let (sentence, after) = rest.split_at(end.map_or(rest.len(), |place| place + 1));
        rest = after;
        Some(sentence)
    })
}

/// How much speaks for each tongue.
#[derive(Clone, Copy, Debug, Default)]
struct Signs {
    points: [u32; Tongue::COUNT],
    /// Those that a sentence starts with a stop word of.
    started: Tongues,
    /// Whether the last word was a stop word of German and not of English.
    after_german: bool,
}

impl Signs {
    fn add(&mut self, tongues: Tongues, points: u32) {
        let mut left = tongues.0;
        while left != 0 {
            self.points[left.trailing_zeros() as usize] += points;
            left &= left - 1;
        }
    }

    /// Forgets all others.
    fn keep(&mut self, tongues: Tongues) {
        for (index, points) in self.points.iter_mut().enumerate() {
            if tongues.0 & (1 << index) == 0 {
                *points = 0;
            }
        }
    }

    fn clear(&self, needed: u32) -> Option<Tongue> {
        let of = |tongue: &Tongue| {
            let points = self.points[tongue.index()];
            points + u32::from(points > 1 && self.started.contains(*tongue))
        };
        let best =
            Tongue::all().reduce(|best, next| if of(&next) > of(&best) { next } else { best })?;
        let others = Tongue::all().filter(|other| !are_alike(best, *other));
        let second = others.map(|other| of(&other)).max().unwrap_or(0);
        (of(&best) >= needed && of(&best) >= second + CLEAR).then_some(best)
    }

    /// Whether they speak for something else than English.
    fn are_foreign(&self) -> bool {
        let english = self.points[Tongue::In(Language::English).index()];
        let foreign = self.points.iter().max().copied().unwrap_or(0);
        foreign >= CLEAR && foreign > 2 * english
    }

    fn read(&mut self, text: &str) {
        let bytes = text.as_bytes();
        // Whether a sentence starts with the next word.
        let mut is_first = true;
        let is_letter = |byte: &u8| byte.is_ascii_alphabetic() || *byte >= 0x80;
        let is_joiner = |byte: &u8| byte.is_ascii_digit() || JOINERS.as_bytes().contains(byte);
        let mut place = 0;
        while let Some(byte) = bytes.get(place) {
            if !is_letter(byte) {
                is_first |= matches!(byte, b'.' | b'!' | b'?' | b'\n');
                place += 1;
                continue;
            }
            let start = place;
            while bytes.get(place).is_some_and(is_letter) {
                place += 1;
            }
            // A part of a path, an address or an identifier is none of the text. A full stop at its end joins nothing.
            let follows = start > 0 && is_joiner(&bytes[start - 1]);
            let goes_on = bytes.get(place).is_some_and(is_joiner)
                && bytes.get(place + 1).is_some_and(u8::is_ascii_alphanumeric);
            if !follows && !goes_on {
                self.read_word(&text[start..place], is_first);
            }
            is_first = false;
        }
    }

    fn read_word(&mut self, word: &str, is_first: bool) {
        // Quotation marks and the like, which are outside of ASCII too.
        let bare = word.trim_matches(|c: char| !c.is_alphabetic());
        if bare.len() < word.len() && word.starts_with(['¿', '¡']) {
            self.add(of(&[Language::Spanish]), 2);
        }
        let word = bare;
        let is_capital = word.chars().next().is_some_and(char::is_uppercase);
        let points = if is_capital { 1 } else { 2 };
        let german = Tongue::In(Language::German);
        if std::mem::take(&mut self.after_german) && is_capital && !is_first {
            self.add(std::iter::once(german).collect(), 1);
        }
        let mut lower = [0; MAX_WORD_BYTES];
        let folded;
        let known = if word.is_ascii() {
            let Some(lower) = lower.get_mut(..word.len()) else {
                return;
            };
            lower.copy_from_slice(word.as_bytes());
            lower.make_ascii_lowercase();
            std::str::from_utf8(lower).unwrap_or_default()
        } else {
            let letters = with_letters(word);
            // One that none of the languages has leaves little doubt.
            let is_plain = letters.contains(Tongue::Plain);
            self.add(letters, if is_plain { 2 * points } else { points });
            folded = fold(word);
            &folded
        };
        if let Some(told) = STOP_WORDS.get(known) {
            let english = Tongue::In(Language::English);
            self.after_german = told.stop.contains(german) && !told.stop.contains(english);
            let is_capitals = word.chars().nth(1).is_some_and(char::is_uppercase);
            if is_first && is_capital && !is_capitals && !told.starts_names {
                self.started = self.started.union(told.stop);
            }
            self.add(told.stop, points);
            self.add(told.ordinary, 1);
        } else if known.len() >= MIN_ENDING_CHARS {
            self.add(with_ending(known), 1);
        }
    }
}

/// Whether two are the same or so much alike that it does little harm to take one for the other.
fn are_alike(a: Tongue, b: Tongue) -> bool {
    let is_either = |tongue| matches!(tongue, Tongue::In(Language::Danish | Language::Norwegian));
    a == b || (is_either(a) && is_either(b))
}

/// Stop words of other languages that are ordinary words, abbreviations or parts of names in English as well, or in code.
const ORDINARY: &str = "ad al also alt ate avant bare bent bin c car chi col com come comment con dal del di die dies dig dine dog door \
    e elk end era eras et etc even fa fare font fur gore ham hat hay heel hem hit inn j lo manga man meme memes men \
    mere met mi min mine mod n non o op par pendant per plus pour sans se sea sedan ser si sin sit solo son soy \
    state tale tales tan tel till ton van var via war wilt word y ya";

/// Stop words that names of places and people start with, as in `Los Angeles` and `Van Gogh`.
const NAME_STARTS: &str = "da de del di don du el il la las le les los o van von";

/// What a stop word tells.
#[derive(Default)]
struct Told {
    /// The languages that have it.
    stop: Tongues,
    /// English, if it is an ordinary word there.
    ordinary: Tongues,
    /// Whether many names start with it.
    starts_names: bool,
}

/// FNV-1a. Every word of every text is looked up, and nobody chooses the words of the tables.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type Words<T> = HashMap<&'static str, T, BuildHasherDefault<Fnv>>;

static STOP_WORDS: LazyLock<Words<Told>> = LazyLock::new(|| {
    let mut words: Words<Told> = HashMap::default();
    for language in Language::ALL {
        for word in language.stop_words() {
            words
                .entry(word)
                .or_default()
                .stop
                .insert(Tongue::In(language));
        }
    }
    let english = Tongue::In(Language::English);
    for word in ORDINARY.split_ascii_whitespace() {
        if let Some(told) = words.get_mut(word)
            && !told.stop.contains(english)
        {
            told.ordinary.insert(english);
        }
    }
    for word in NAME_STARTS.split_ascii_whitespace() {
        if let Some(told) = words.get_mut(word) {
            told.starts_names = true;
        }
    }
    words
});

fn of(languages: &[Language]) -> Tongues {
    languages.iter().copied().map(Tongue::In).collect()
}

/// The languages that have every letter of a word that is not ASCII. [`Tongue::Plain`] stands for all without a stemmer.
fn with_letters(word: &str) -> Tongues {
    let letters = word
        .chars()
        .filter(|letter| !letter.is_ascii() && letter.is_alphabetic());
    let plain: Tongues = std::iter::once(Tongue::Plain).collect();
    let both = |all: Tongues, letter: Tongues| {
        if all == plain || letter == plain {
            plain
        } else {
            Tongues(all.0 & letter.0)
        }
    };
    letters.map(with_letter).reduce(both).unwrap_or_default()
}

fn with_letter(letter: char) -> Tongues {
    use Language::{
        Danish, Dutch, French, German, Italian, Norwegian, Portuguese, Spanish, Swedish,
    };
    match letter.to_lowercase().next().unwrap_or(letter) {
        'ß' | 'ü' => of(&[German]),
        'ä' | 'ö' => of(&[German, Swedish]),
        'å' => of(&[Danish, Norwegian, Swedish]),
        'æ' | 'ø' => of(&[Danish, Norwegian]),
        'ñ' => of(&[Spanish]),
        'ã' | 'õ' => of(&[Portuguese]),
        'ç' | 'â' | 'ê' | 'ô' => of(&[French, Portuguese]),
        'œ' | 'î' | 'û' => of(&[French]),
        'à' | 'è' | 'ù' => of(&[French, Italian]),
        'ì' | 'ò' => of(&[Italian]),
        'é' => of(&[French, Portuguese, Spanish]),
        'á' | 'í' | 'ó' | 'ú' => of(&[Portuguese, Spanish]),
        'ë' | 'ï' => of(&[Dutch, French]),
        // Another script says nothing about the words around it, and a stemmer leaves it alone.
        letter if is_latin(letter) => std::iter::once(Tongue::Plain).collect(),
        _ => Tongues::default(),
    }
}

/// The languages in which many words end like a folded one.
fn with_ending(word: &str) -> Tongues {
    use Language::{
        Danish, Dutch, English, French, German, Italian, Norwegian, Portuguese, Spanish, Swedish,
    };
    const ENDINGS: [(&str, &[Language]); 42] = [
        ("ing", &[English, Dutch, Danish, Norwegian, Swedish]),
        ("ings", &[English]),
        ("ness", &[English]),
        ("tion", &[English, French, German, Swedish]),
        ("tions", &[English, French]),
        ("ment", &[English, French, Dutch]),
        ("ments", &[English, French]),
        ("ally", &[English]),
        ("able", &[English, French]),
        ("ung", &[German]),
        ("ungen", &[German]),
        ("keit", &[German]),
        ("heit", &[German]),
        ("schaft", &[German]),
        ("lich", &[German]),
        ("lichen", &[German]),
        ("ischen", &[German]),
        ("ieren", &[German]),
        ("heid", &[Dutch]),
        ("lijk", &[Dutch]),
        ("lijke", &[Dutch]),
        ("eerd", &[Dutch]),
        ("cion", &[Spanish]),
        ("ciones", &[Spanish]),
        ("idad", &[Spanish]),
        ("iendo", &[Spanish]),
        ("cao", &[Portuguese]),
        ("coes", &[Portuguese]),
        ("idade", &[Portuguese]),
        ("zione", &[Italian]),
        ("zioni", &[Italian]),
        ("mente", &[Italian, Portuguese, Spanish]),
        ("mento", &[Italian, Portuguese]),
        ("ique", &[French]),
        ("euse", &[French]),
        ("aient", &[French]),
        ("else", &[Danish, Norwegian]),
        ("elser", &[Danish, Norwegian]),
        ("hed", &[Danish]),
        ("arna", &[Swedish]),
        ("erna", &[Swedish]),
        ("skap", &[Norwegian, Swedish]),
    ];
    /// Those of the table for every last letter.
    static BY_LETTER: LazyLock<[Vec<(&str, Tongues)>; 26]> = LazyLock::new(|| {
        std::array::from_fn(|letter| {
            let ends = |ending: &str| ending.bytes().last() == Some(b'a' + letter as u8);
            let endings = ENDINGS.iter().filter(|(ending, _)| ends(ending));
            endings
                .map(|(ending, languages)| (*ending, of(languages)))
                .collect()
        })
    });
    let last = word.bytes().last().unwrap_or_default();
    let Some(endings) = BY_LETTER.get(usize::from(last.wrapping_sub(b'a'))) else {
        return Tongues::default();
    };
    let found = endings.iter().filter(|(ending, _)| word.ends_with(ending));
    found.fold(Tongues::default(), |all, (_, tongues)| all.union(*tongues))
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    fn written(text: &str, before: Option<Tongue>) -> Written {
        let before = || Ok::<_, std::convert::Infallible>(before);
        let choice = Choice::new(&[Language::Automatic]);
        choice.written(&[text], before).unwrap()
    }

    fn codes(text: &str) -> Vec<&'static str> {
        let Written { main, all } = written(text, None);
        let others = all.iter().filter(|tongue| *tongue != main);
        let all = std::iter::once(main).chain(others);
        all.map(|tongue| tongue.language().map_or("-", Language::code))
            .collect()
    }

    #[derive(Deserialize)]
    struct Line {
        language: String,
        text: String,
    }

    /// Ten short sentences in each of ten languages. What is not told is taken for plain words or for English, and hardly ever
    /// for a third language.
    #[test]
    fn single_sentences_mostly_tell_their_language() {
        let lines = include_str!("../../../../tests/fixtures/multilingual/sentences.jsonl");
        let lines = lines
            .lines()
            .map(|line| serde_json::from_str::<Line>(line).unwrap());
        let (mut right, mut wrong) = (0, 0);
        for Line { language, text } in lines {
            let found = written(&text, None).main;
            match Language::from_code(&language) {
                Some(language) => {
                    let is_right = are_alike(found, Tongue::In(language));
                    right += usize::from(is_right);
                    let is_untold = matches!(found, Tongue::Plain | Tongue::In(Language::English));
                    wrong += usize::from(!is_right && !is_untold);
                }
                // One without a stemmer.
                None => {
                    right += usize::from(found == Tongue::Plain);
                    wrong += usize::from(!matches!(
                        found,
                        Tongue::Plain | Tongue::In(Language::English)
                    ));
                }
            }
        }
        assert!(right >= 80, "{right}");
        assert!(wrong <= 5, "{wrong}");
    }

    #[test]
    fn what_a_text_quotes_or_names_does_not_change_its_language() {
        for text in [
            "The civil war ended in 1865.",
            "Dinner in Los Angeles with Mira",
            "var a = 1; var b = 2;",
            "for item in list: print(item)",
            "See https://example.com/de/der/die/das and ./la/casa/de.txt",
            "Retries failed",
            "E-311",
            "",
        ] {
            assert_eq!(codes(text), ["en"], "{text}");
        }
        assert_eq!(
            codes("Der Fehler steckt noch in `is_not_the_case`."),
            ["de"]
        );
        assert_eq!(codes("Mira wohnt jetzt in New York."), ["de"]);
    }

    #[test]
    fn a_text_in_two_languages_has_both() {
        let text = "Wir verschieben den Umzug auf nächste Woche. She wrote that the backup has not \
                    been checked and that we should not touch it.";
        assert_eq!(codes(text), ["en", "de"]);
        // A few words are a quotation.
        assert_eq!(
            codes("The sign at the door says that they are closed, or zu ist zu."),
            ["en"]
        );
    }

    #[test]
    fn what_does_not_tell_is_like_what_comes_before() {
        let german = Tongue::In(Language::German);
        assert_eq!(written("Mietvertrag", Some(german)).main, german);
        assert_eq!(
            written("Mietvertrag", None).main,
            Tongue::In(Language::English)
        );
        // It is not English, and that is all there is to know.
        assert_eq!(written("Łódź", None).main, Tongue::Plain);
    }

    #[test]
    fn a_code_is_read_as_it_was_written() {
        let both = written(
            "Der Vertrag ist da und wir sind froh. The contract is here and we are glad about it.",
            None,
        );
        assert_eq!(both.all.iter().count(), 2);
        assert_eq!(Written::from_code(both.code()), Some(both));
        for wrong in [-1, 0, 15, i64::MAX] {
            assert_eq!(Written::from_code(wrong), None, "{wrong}");
        }
    }

    /// Those languages have to be told apart by their words, and the numbers are written to the file.
    #[test]
    fn every_language_has_its_place_and_its_tag() {
        let mut tags: Vec<_> = Tongue::all().map(Tongue::tag).collect();
        tags.sort_unstable();
        tags.dedup();
        assert_eq!(tags.len(), Tongue::COUNT);
        let codes: Vec<_> = Tongue::all()
            .map(|tongue| Written::only(tongue).code() & 15)
            .collect();
        assert_eq!(codes, (0..11).collect::<Vec<_>>());
        for word in ORDINARY.split_ascii_whitespace() {
            assert!(STOP_WORDS.contains_key(word), "{word}");
        }
    }
}
