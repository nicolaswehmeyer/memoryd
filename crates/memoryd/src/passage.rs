//! Splits text into passages.
//!
//! The passages of a text cover it completely and in order: joining them gives the original, byte for byte. That is
//! what lets the store keep text only once.
//!
//! Where a text is split depends on what is written around the place and not on how far it is from the start. Every
//! possible boundary has a hash of the text that follows it. Boundaries are tried from the lowest hash to the highest,
//! and one becomes a split if the stretch it lies in is still too long and enough remains on both sides. A paragraph
//! inserted at the top of a document therefore changes the passages next to it and leaves the others alone, while the
//! same text always gives the same passages. Packing blocks from the start would move every split after an insertion.

use std::collections::BTreeSet;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::PassageSizes;

/// A piece of a text with the headings above it, outermost first, joined by ` > `.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Passage<'a> {
    pub(crate) heading: String,
    pub(crate) text: &'a str,
}

/// Splits at headings and blocks, and inside a block only when it is too long. Never returns an empty list, so that a
/// source with a title but no text is still found.
pub(crate) fn split<'a>(text: &'a str, sizes: &PassageSizes) -> Vec<Passage<'a>> {
    if text.is_empty() {
        return vec![Passage {
            heading: String::new(),
            text,
        }];
    }
    // With this margin and atoms of this size, a stretch longer than `max` always has a boundary that may be used: the
    // first one behind the margin is still before the margin of the other end.
    let least = sizes.tail.min(sizes.max.saturating_sub(1) / 2);
    let atoms = Atoms::of(text, sizes.max.saturating_sub(2 * least).max(1));

    let mut splits = Splits::new(&atoms);
    splits.add(Boundary::Section, sizes.tail, 0);
    splits.add(Boundary::Block, sizes.target_min, sizes.target_max);
    splits.add(Boundary::Block, least, sizes.max);
    splits.add(Boundary::Sentence, sizes.target_min, sizes.max);
    for boundary in [
        Boundary::Sentence,
        Boundary::Word,
        Boundary::Grapheme,
        Boundary::Char,
    ] {
        splits.add(boundary, least, sizes.max);
    }
    splits.passages(text)
}

/// What a split would separate, best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Boundary {
    /// Before a heading.
    Section,
    /// Between two blocks.
    Block,
    Sentence,
    /// Between words, and between a heading and what it is about.
    Word,
    Grapheme,
    /// Inside a grapheme, which can be arbitrarily long.
    Char,
}

/// A stretch of text that is never split.
struct Atom {
    /// Where it starts, in bytes and in characters.
    start: usize,
    chars_before: usize,
    boundary: Boundary,
    hash: u64,
    /// Index of the headings above it.
    path: usize,
}

struct Atoms {
    list: Vec<Atom>,
    /// Joined headings; every heading starts a new entry.
    paths: Vec<String>,
    chars: usize,
    /// Longest atom.
    max: usize,
}

impl Atoms {
    fn of(text: &str, max: usize) -> Self {
        let mut atoms = Self {
            list: Vec::new(),
            paths: vec![String::new()],
            chars: 0,
            max,
        };
        let mut titles: Vec<(usize, &str)> = Vec::new();
        let mut after_heading = false;
        for block in blocks(text) {
            if let Some((level, title)) = block.heading {
                titles.retain(|(above, _)| *above < level);
                titles.push((level, title));
                let path: Vec<_> = titles.iter().map(|(_, title)| *title).collect();
                atoms.paths.push(path.join(" > "));
            }
            let boundary = match block.heading {
                _ if after_heading => Boundary::Word,
                Some(_) => Boundary::Section,
                None => Boundary::Block,
            };
            after_heading = block.heading.is_some();
            let start = block.range.start;
            atoms.collect(&text[block.range], start, boundary, &LEVELS);
        }
        atoms
    }

    fn collect(&mut self, unit: &str, start: usize, boundary: Boundary, levels: &[Level]) {
        let chars = char_count(unit);
        let Some((level, finer)) = levels.split_first().filter(|_| chars > self.max) else {
            self.list.push(Atom {
                start,
                chars_before: self.chars,
                boundary,
                hash: hash(unit.trim_end()),
                path: self.paths.len() - 1,
            });
            self.chars += chars;
            return;
        };
        let (mut start, mut boundary) = (start, boundary);
        for piece in level.pieces(unit, self.max) {
            self.collect(piece, start, boundary, finer);
            start += piece.len();
            boundary = level.boundary;
        }
    }
}

/// A way to take a unit of text apart.
struct Level {
    boundary: Boundary,
    bounds: fn(&str) -> Vec<&str>,
    /// Whether to join small pieces. Below the sentence the pieces are tiny, and encoded data has millions of them.
    joins: bool,
}

const LEVELS: [Level; 4] = [
    Level {
        boundary: Boundary::Sentence,
        bounds: |text| text.split_sentence_bounds().collect(),
        joins: false,
    },
    Level {
        boundary: Boundary::Word,
        bounds: |text| text.split_word_bounds().collect(),
        joins: true,
    },
    Level {
        boundary: Boundary::Grapheme,
        bounds: |text| text.graphemes(true).collect(),
        joins: true,
    },
    Level {
        boundary: Boundary::Char,
        bounds: |text| text.split_inclusive(|_: char| true).collect(),
        joins: true,
    },
];

impl Level {
    fn pieces<'a>(&self, unit: &'a str, max: usize) -> Vec<&'a str> {
        let pieces = (self.bounds)(unit);
        if !self.joins {
            return pieces;
        }
        let limit = max.div_ceil(16);
        let mut joined = Vec::new();
        let (mut start, mut end, mut size) = (0, 0, 0);
        for piece in pieces {
            let chars = char_count(piece);
            if size > 0 && size + chars > limit {
                joined.push(&unit[start..end]);
                (start, size) = (end, 0);
            }
            end += piece.len();
            size += chars;
        }
        joined.push(&unit[start..end]);
        joined
    }
}

struct Splits<'a> {
    atoms: &'a Atoms,
    /// Indices of the atoms that start a passage, and the end.
    starts: BTreeSet<usize>,
}

impl<'a> Splits<'a> {
    fn new(atoms: &'a Atoms) -> Self {
        Self {
            atoms,
            starts: BTreeSet::from([0, atoms.list.len()]),
        }
    }

    /// Characters before an atom, or in the whole text for the end.
    fn position(&self, index: usize) -> usize {
        let atom = self.atoms.list.get(index);
        atom.map_or(self.atoms.chars, |atom| atom.chars_before)
    }

    /// Splits stretches longer than `limit` at boundaries of one kind, leaving at least `margin` on both sides.
    ///
    /// One look at each boundary is enough: stretches only get shorter, so one that may not be used now never may.
    fn add(&mut self, boundary: Boundary, margin: usize, limit: usize) {
        let mut candidates: Vec<(u64, usize)> = self
            .atoms
            .list
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, atom)| atom.boundary == boundary)
            .map(|(index, atom)| (atom.hash, index))
            .collect();
        candidates.sort_unstable();
        for (_, index) in candidates {
            let before = self.starts.range(..index).next_back();
            let after = self.starts.range(index..).next();
            let (Some(&before), Some(&after)) = (before, after) else {
                continue;
            };
            let place = self.position(index);
            let (left, right) = (place - self.position(before), self.position(after) - place);
            // A boundary that is a split already has nothing on its right.
            if after != index && left + right > limit && left >= margin && right >= margin {
                self.starts.insert(index);
            }
        }
    }

    fn passages<'t>(&self, text: &'t str) -> Vec<Passage<'t>> {
        let atoms = &self.atoms.list;
        self.starts
            .iter()
            .zip(self.starts.iter().skip(1))
            .map(|(&first, &next)| {
                let end = atoms.get(next).map_or(text.len(), |atom| atom.start);
                Passage {
                    heading: self.atoms.paths[self.main_path(first, next)].clone(),
                    text: &text[atoms[first].start..end],
                }
            })
            .collect()
    }

    /// The headings above most of a passage, the last ones among equals. Short sections share a passage.
    fn main_path(&self, first: usize, next: usize) -> usize {
        let (mut best, mut most) = (0, 0);
        let mut section = first;
        for index in first..next {
            let path = self.atoms.list[index].path;
            if path != self.atoms.list[section].path {
                section = index;
            }
            let size = self.position(index + 1) - self.position(section);
            if size >= most {
                (best, most) = (path, size);
            }
        }
        best
    }
}

/// FNV-1a with a final mix, written out because the passages of a text must not change with a version of Rust.
pub(crate) fn hash(text: &str) -> u64 {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let hash = (hash ^ (hash >> 32)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    hash ^ (hash >> 29)
}

struct Block<'a> {
    range: Range<usize>,
    /// Level and title when the block is a heading.
    heading: Option<(usize, &'a str)>,
}

/// Headings, fenced code and paragraphs. Blank lines belong to the block before them.
fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks: Vec<Block<'_>> = Vec::new();
    let mut fence: Option<&str> = None;
    let mut starts_block = true;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let range = offset..offset + line.len();
        offset = range.end;
        if let Some(open) = fence {
            if closes_fence(line, open) {
                fence = None;
                starts_block = true;
            }
            extend(&mut blocks, range);
            continue;
        }
        if line.trim().is_empty() {
            starts_block = true;
            extend(&mut blocks, range);
            continue;
        }
        fence = opens_fence(line);
        let heading = parse_heading(line);
        if starts_block || fence.is_some() || heading.is_some() {
            blocks.push(Block { range, heading });
        } else {
            extend(&mut blocks, range);
        }
        starts_block = heading.is_some();
    }
    blocks
}

fn extend(blocks: &mut Vec<Block<'_>>, range: Range<usize>) {
    match blocks.last_mut() {
        Some(last) => last.range.end = range.end,
        None => blocks.push(Block {
            range,
            heading: None,
        }),
    }
}

/// Up to three spaces may precede Markdown markers; four make a code block.
fn unindent(line: &str) -> Option<&str> {
    let content = line.trim_start_matches(' ');
    (line.len() - content.len() <= 3).then_some(content)
}

fn parse_heading(line: &str) -> Option<(usize, &str)> {
    let line = unindent(line)?;
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    if !(1..=6).contains(&level) || !title.starts_with(char::is_whitespace) {
        return None;
    }
    let title = title.trim();
    let bare = title.trim_end_matches('#');
    // Closing marks count only after a space, so `# C#` keeps its name.
    let title = if bare.is_empty() || bare.ends_with(char::is_whitespace) {
        bare.trim_end()
    } else {
        title
    };
    (!title.is_empty()).then_some((level, title))
}

/// The run of backticks or tildes that opens a fenced code block.
fn opens_fence(line: &str) -> Option<&str> {
    let line = unindent(line)?;
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = line.trim_start_matches(mark);
    let run = &line[..line.len() - info.len()];
    // Backticks later in the line make it inline code.
    (run.len() >= 3 && !(mark == '`' && info.contains('`'))).then_some(run)
}

fn closes_fence(line: &str, open: &str) -> bool {
    unindent(line).is_some_and(|line| {
        let line = line.trim_end();
        line.starts_with(open) && line.trim_start_matches(&open[..1]).is_empty()
    })
}

/// The longest start of `text` that fits into `max` characters and ends with a sentence; `None` when not even the first
/// sentence fits.
pub(crate) fn cut_at_sentence(text: &str, max: usize) -> Option<&str> {
    cut(text, text.split_sentence_bounds(), max)
}

/// Like [`cut_at_sentence`], but ends at a word, or inside the first word when that alone is too long.
pub(crate) fn cut_at_word(text: &str, max: usize) -> &str {
    cut(text, text.split_word_bounds(), max).unwrap_or_else(|| {
        let end = text.char_indices().nth(max).map(|(end, _)| end);
        &text[..end.unwrap_or(text.len())]
    })
}

fn cut<'a>(text: &'a str, units: impl Iterator<Item = &'a str>, max: usize) -> Option<&'a str> {
    let mut chars = 0;
    let mut end = 0;
    for unit in units {
        // White space after a sentence does not count against the limit.
        if chars + char_count(unit.trim_end()) > max {
            break;
        }
        chars += char_count(unit);
        end += unit.len();
    }
    let cut = text[..end].trim_end();
    (!cut.is_empty()).then_some(cut)
}

pub(crate) fn char_count(text: &str) -> usize {
    text.chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn split_default(text: &str) -> Vec<Passage<'_>> {
        split(text, &PassageSizes::default())
    }

    /// Sentences adding up to exactly `chars`, including the blank line after them.
    fn paragraph(chars: usize) -> String {
        let sentence = "Seven words make up this short sentence. ";
        let mut text: String = sentence.chars().cycle().take(chars - 3).collect();
        text.push_str(".\n\n");
        text
    }

    #[test]
    fn a_short_text_is_one_passage_under_its_last_heading() {
        let text = "# Retries\n\nWe retry three times.\n\n## Limits\n\nNever more than a minute.\n";
        let passages = split_default(text);
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].heading, "Retries > Limits");
        assert_eq!(passages[0].text, text);
    }

    #[test]
    fn sections_of_some_size_stay_apart() {
        let text = format!("# A\n\n{}# B\n\n{}", paragraph(300), paragraph(300));
        let passages = split_default(&text);
        let headings: Vec<_> = passages.iter().map(|p| p.heading.as_str()).collect();
        assert_eq!(headings, ["A", "B"]);
    }

    #[test]
    fn paragraphs_are_joined_to_the_target() {
        let passages = paragraph(300).repeat(7);
        let sizes: Vec<_> = split_default(&passages)
            .iter()
            .map(|p| char_count(p.text))
            .collect();
        assert_eq!(sizes.iter().sum::<usize>(), 2100);
        assert!(
            sizes.iter().all(|size| (400..=900).contains(size)),
            "{sizes:?}"
        );
    }

    #[test]
    fn a_short_tail_joins_the_passage_before() {
        let text = format!("{}{}", paragraph(850), paragraph(120));
        assert_eq!(split_default(&text).len(), 1);
        let text = format!("{}{}", paragraph(850), paragraph(450));
        assert_eq!(split_default(&text).len(), 2);
    }

    #[test]
    fn a_short_section_takes_the_heading_of_the_longer_one() {
        let text = format!("# Long\n\n{}# Short\n\nA line.\n", paragraph(600));
        let passages = split_default(&text);
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].heading, "Long");
    }

    #[test]
    fn a_passage_does_not_end_with_a_lone_heading() {
        for word in ["amber", "basalt", "cedar", "delta", "ember", "flint"] {
            let text: String = (0..8)
                .map(|n| format!("# {word} {n}\n\n{word} {n} {}", paragraph(250 + 90 * n)))
                .collect();
            for passage in split_default(&text) {
                let last = passage.text.trim_end().lines().last().unwrap();
                assert!(!last.starts_with('#'), "{last}");
            }
        }
    }

    /// A small generator, so that the statistics below are the same in every run.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (self.0 >> 33) as usize % limit
        }

        fn sentence(&mut self) -> String {
            let n = self.below(1_000_000);
            format!("Entry {n} says a few words about something. ")
        }

        fn paragraph(&mut self) -> String {
            let sentences = 1 + self.below(11);
            let text: String = (0..sentences).map(|_| self.sentence()).collect();
            format!("{}\n\n", text.trim_end())
        }
    }

    /// Edits a text of many units in one place again and again and counts the passages that are new each time.
    fn passages_changed_by_edits(unit: fn(&mut Random) -> String, count: usize) -> (f64, usize) {
        let mut random = Random(7);
        let (mut total, mut worst) = (0, 0);
        let rounds = 600;
        for round in 0..rounds {
            let mut units: Vec<_> = (0..count).map(|_| unit(&mut random)).collect();
            let before = units.concat();
            let place = if round % 3 == 0 {
                0
            } else {
                random.below(count)
            };
            match round % 4 {
                0 | 1 => units.insert(place, unit(&mut random)),
                2 => units[place] = units[place].replacen("Entry", "Note", 1),
                _ => drop(units.remove(place)),
            }
            let after = units.concat();
            let known: BTreeSet<_> = split_default(&before).iter().map(|p| p.text).collect();
            let passages = split_default(&after);
            assert!(passages.len() > 15);
            let new = passages.iter().filter(|p| !known.contains(p.text)).count();
            total += new;
            worst = worst.max(new);
        }
        (total as f64 / f64::from(rounds), worst)
    }

    #[test]
    fn an_edit_changes_only_the_passages_around_it() {
        for (name, unit, count) in [
            ("paragraphs", Random::paragraph as fn(&mut Random) -> _, 80),
            ("sentences of one paragraph", Random::sentence, 600),
        ] {
            let (average, worst) = passages_changed_by_edits(unit, count);
            println!("{name}: {average:.2} new passages per edit, at most {worst}");
            assert!(average < 2.0, "{name}: {average}");
            assert!(worst <= 6, "{name}: {worst}");
        }
    }

    #[test]
    fn a_heading_is_not_separated_from_a_long_paragraph() {
        let text = format!("## Notes\n\n{}", paragraph(1299));
        let passages = split_default(&text);
        assert!(passages[0].text.starts_with("## Notes\n\nSeven words"));
        assert!(passages.iter().all(|p| p.heading == "Notes"));
    }

    #[test]
    fn long_paragraphs_break_at_sentences() {
        let text = paragraph(5000);
        let passages = split_default(&text);
        assert!(passages.len() > 4);
        for passage in passages {
            assert!(passage.text.trim_end().ends_with('.'));
        }
    }

    #[test]
    fn headings_in_code_are_code() {
        let text = "```sh\n# not a heading\n\n## nor this\n```\n\n# Real #\nA text that is longer than the code.";
        assert_eq!(split_default(text)[0].heading, "Real");
        assert_eq!(parse_heading("# C#\n"), Some((1, "C#")));
        assert_eq!(parse_heading("#hashtag\n"), None);
        assert_eq!(parse_heading("    # indented\n"), None);
    }

    #[test]
    fn cutting_prefers_sentences() {
        let text = "One is short. Two is a little longer. Three.";
        assert_eq!(cut_at_sentence(text, 13), Some("One is short."));
        assert_eq!(cut_at_sentence(text, 30), Some("One is short."));
        assert_eq!(cut_at_sentence(text, 5), None);
        assert_eq!(cut_at_word(text, 8), "One is");
        assert_eq!(cut_at_word("abcdefgh", 3), "abc");
        assert_eq!(cut_at_word("abc", 0), "");
    }

    proptest! {
        #[test]
        fn passages_tile_the_text_within_the_limit(
            text in "(\\PC{0,40}|# [a-z]{0,9}|```|\\n|[a-z ]{0,300}[.!] ){0,40}",
            tail in 0usize..20,
            step in 1usize..40,
        ) {
            let sizes = PassageSizes {
                tail,
                target_min: tail + step,
                target_max: tail + 2 * step,
                max: tail + 3 * step,
            };
            let passages = split(&text, &sizes);
            let joined: String = passages.iter().map(|p| p.text).collect();
            prop_assert_eq!(&joined, &text);
            for passage in &passages {
                prop_assert!(char_count(passage.text) <= sizes.max);
            }
        }

        #[test]
        fn cuts_never_exceed_the_limit(text in "\\PC{0,200}", max in 0usize..100) {
            prop_assert!(char_count(cut_at_word(&text, max)) <= max);
            if let Some(cut) = cut_at_sentence(&text, max) {
                prop_assert!(char_count(cut) <= max);
            }
        }
    }
}
