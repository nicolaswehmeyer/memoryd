use std::borrow::Cow;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// Lowercase, compatibility forms unified, accents removed from Latin and Greek letters.
///
/// Marks of other scripts are kept because they change the letter (Cyrillic й, Japanese が, Indic vowel signs).
pub(crate) fn fold(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
            Cow::Owned(text.to_ascii_lowercase())
        } else {
            Cow::Borrowed(text)
        };
    }
    let mut folded = String::with_capacity(text.len());
    let mut accents_matter = false;
    // Decompose before lowercasing: some compatibility characters decompose to capitals.
    for c in text.nfkd().flat_map(char::to_lowercase) {
        if is_combining_mark(c) {
            let is_accent = ('\u{300}'..='\u{36f}').contains(&c);
            if accents_matter || !is_accent {
                folded.push(c);
            }
        } else {
            accents_matter =
                !matches!(c, '\0'..='\u{24f}' | '\u{370}'..='\u{3ff}' | '\u{1e00}'..='\u{1fff}');
            match c {
                'ß' => folded.push_str("ss"),
                _ => folded.push(c),
            }
        }
    }
    Cow::Owned(folded.nfc().collect())
}

/// Scripts written without spaces between words, for which text is indexed as character pairs.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}'   // Hiragana, Katakana
        | '\u{31f0}'..='\u{31ff}' // Katakana extensions
        | '\u{3400}'..='\u{4dbf}' // Han extension A
        | '\u{4e00}'..='\u{9fff}' // Han
        | '\u{f900}'..='\u{faff}' // Han compatibility
        | '\u{20000}'..='\u{323af}' // Han extensions B and later
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_case_and_compatibility_forms_disappear() {
        assert_eq!(fold("Café"), "cafe");
        assert_eq!(fold("Cafe\u{301}"), "cafe");
        assert_eq!(fold("STRASSE"), fold("Straße"));
        assert_eq!(fold("ﬁle ① İ"), "file 1 i");
        assert_eq!(fold("Αθήνα"), "αθηνα");
    }

    #[test]
    fn marks_that_make_another_letter_stay() {
        assert_eq!(fold("Йод"), "йод");
        assert_eq!(fold("が"), "が");
        assert_eq!(fold("한국"), "한국");
        assert_eq!(fold("हिन्दी"), "हिन्दी");
    }
}
