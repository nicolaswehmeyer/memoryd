//! Splits text into passages.
//!
//! The passages of a text cover it completely and in order: joining them gives the original, byte for byte. That is
//! what lets the store keep text only once.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::PassageSizes;

/// A piece of a text with the headings above it, outermost first, joined by ` > `.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Passage<'a> {
    pub(crate) heading: String,
    pub(crate) text: &'a str,
}

/// Splits at headings and blocks and packs them to the target size. Never returns an empty list, so that a source with
/// a title but no text is still found.
pub(crate) fn split<'a>(text: &'a str, sizes: &PassageSizes) -> Vec<Passage<'a>> {
    let mut packer = Packer {
        text,
        sizes: *sizes,
        path: Vec::new(),
        section: 0,
        done: Vec::new(),
        current: None,
    };
    for block in blocks(text) {
        packer.push(block);
    }
    packer.finish()
}

struct Block<'a> {
    range: Range<usize>,
    /// Level and title when the block is a heading.
    heading: Option<(usize, &'a str)>,
}

struct Draft {
    range: Range<usize>,
    chars: usize,
    section: usize,
    heading: String,
}

struct Packer<'a> {
    text: &'a str,
    sizes: PassageSizes,
    path: Vec<(usize, &'a str)>,
    section: usize,
    done: Vec<Draft>,
    current: Option<Draft>,
}

impl<'a> Packer<'a> {
    fn push(&mut self, block: Block<'a>) {
        if let Some((level, title)) = block.heading {
            self.close_section();
            self.path.retain(|(above, _)| *above < level);
            self.path.push((level, title));
            self.section += 1;
        }
        // A short start, often just a heading, must not be left alone because the block after it is too long.
        let pending = match &self.current {
            Some(current) if current.chars < self.sizes.tail => current.chars,
            _ => 0,
        };
        if char_count(&self.text[block.range.clone()]) + pending > self.sizes.max {
            for range in split_long(self.text, block.range, self.sizes.target_max - pending) {
                self.append(range);
            }
        } else {
            self.append(block.range);
        }
    }

    fn append(&mut self, range: Range<usize>) {
        let chars = char_count(&self.text[range.clone()]);
        let titles: Vec<_> = self.path.iter().map(|(_, title)| *title).collect();
        let heading = titles.join(" > ");
        if let Some(current) = &mut self.current {
            let sum = current.chars + chars;
            let fits = sum <= self.sizes.target_max
                || (current.chars < self.sizes.target_min && sum <= self.sizes.max);
            if fits {
                current.range.end = range.end;
                current.chars = sum;
                current.section = self.section;
                current.heading = heading;
                return;
            }
        }
        self.done.extend(self.current.replace(Draft {
            range,
            chars,
            section: self.section,
            heading,
        }));
    }

    /// Before a new section: a short rest joins the passage before it, or waits for the next section when it is all the
    /// section has.
    fn close_section(&mut self) {
        let Some(current) = self.current.take() else {
            return;
        };
        if current.chars >= self.sizes.tail {
            self.done.push(current);
        } else {
            self.current = self.join_previous(current, true);
        }
    }

    fn finish(mut self) -> Vec<Passage<'a>> {
        if let Some(current) = self.current.take() {
            let rest = if current.chars < self.sizes.tail {
                self.join_previous(current, false)
            } else {
                Some(current)
            };
            self.done.extend(rest);
        }
        if self.done.is_empty() {
            return vec![Passage {
                heading: String::new(),
                text: self.text,
            }];
        }
        self.done
            .into_iter()
            .map(|draft| Passage {
                heading: draft.heading,
                text: &self.text[draft.range],
            })
            .collect()
    }

    /// Returns the draft when it could not join.
    fn join_previous(&mut self, draft: Draft, same_section: bool) -> Option<Draft> {
        match self.done.last_mut() {
            Some(previous)
                if previous.chars + draft.chars <= self.sizes.max
                    && (!same_section || previous.section == draft.section) =>
            {
                previous.range.end = draft.range.end;
                previous.chars += draft.chars;
                None
            }
            _ => Some(draft),
        }
    }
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

type Bounds = fn(&str) -> Vec<&str>;

/// Where a block that is too long may be split, best first. Characters come last because a single grapheme can be
/// arbitrarily long.
const SPLIT_LEVELS: [Bounds; 4] = [
    |text| text.split_sentence_bounds().collect(),
    |text| text.split_word_bounds().collect(),
    |text| text.graphemes(true).collect(),
    |text| {
        text.char_indices()
            .map(|(at, c)| &text[at..at + c.len_utf8()])
            .collect()
    },
];

/// Splits a block into parts of at most `max` characters.
fn split_long(text: &str, block: Range<usize>, max: usize) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    collect_parts(
        &text[block.clone()],
        block.start,
        max.max(1),
        &SPLIT_LEVELS,
        &mut parts,
    );
    parts.into_iter().map(|(range, _)| range).collect()
}

fn collect_parts(
    text: &str,
    start: usize,
    max: usize,
    levels: &[Bounds],
    parts: &mut Vec<(Range<usize>, usize)>,
) {
    let Some((bounds, finer)) = levels.split_first() else {
        return;
    };
    let mut offset = start;
    for unit in bounds(text) {
        let chars = char_count(unit);
        let end = offset + unit.len();
        if chars > max && !finer.is_empty() {
            collect_parts(unit, offset, max, finer, parts);
        } else {
            match parts.last_mut() {
                Some((range, size)) if *size + chars <= max => {
                    range.end = end;
                    *size += chars;
                }
                _ => parts.push((offset..end, chars)),
            }
        }
        offset = end;
    }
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
    fn paragraphs_are_packed_to_the_target() {
        let text = paragraph(300).repeat(7);
        let passages = split_default(&text);
        let sizes: Vec<_> = passages.iter().map(|p| char_count(p.text)).collect();
        assert_eq!(sizes, [900, 900, 300]);
    }

    #[test]
    fn a_short_tail_joins_the_passage_before() {
        let text = format!("{}{}", paragraph(850), paragraph(120));
        assert_eq!(split_default(&text).len(), 1);
        let text = format!("{}{}", paragraph(850), paragraph(250));
        assert_eq!(split_default(&text).len(), 2);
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
        let text = "```sh\n# not a heading\n\n## nor this\n```\n\n# Real #\ntext";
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
