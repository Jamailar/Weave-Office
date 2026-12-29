//! Literal search shared by the editor, folder sidebar and command line.
//! Matches are non-overlapping byte ranges in the *original* UTF-8 text.

use memchr::{memchr2_iter, memchr3_iter};
use std::collections::VecDeque;
use std::ops::Range;

/// Preserve the public `edit::find_all` limit for callers requesting a vector.
pub const MATCH_LIMIT: usize = 100_000;

/// Byte ranges of the first 100,000 matches. The editor indexes all matches
/// separately so navigation and highlighting can continue past this limit.
pub fn find_all(text: &str, query: &str, match_case: bool, whole_word: bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    Matcher::new(query, match_case, whole_word).visit(text, |range| {
        out.push(range);
        out.len() < MATCH_LIMIT
    });
    out
}

/// A compiled literal query. Reuse it for multiple fields to share the
/// prefix table and scratch buffer. An empty query never matches.
pub struct Matcher<'a> {
    query: &'a str,
    match_case: bool,
    whole_word: bool,
    needle: Vec<char>,
    prefix: Vec<usize>,
    // Original byte boundaries for the last needle-length lowercase characters.
    // None marks the inside of a multi-character lowercase mapping (e.g. İ).
    starts: VecDeque<Option<usize>>,
}

impl<'a> Matcher<'a> {
    /// Case-insensitive search compares per-character Unicode lowercase mappings.
    /// Whole-word matches cannot touch letters, numbers or underscores.
    pub fn new(query: &'a str, match_case: bool, whole_word: bool) -> Self {
        // A query such as "项目" or "2026" cannot gain a match by lowercasing.
        // Check this shortcut against every Unicode scalar in the tests below.
        let match_case = match_case || query.chars().all(caseless);
        let needle: Vec<_> = if match_case && !whole_word {
            Vec::new() // str::match_indices handles exact literal matches.
        } else if match_case {
            // A rejected word boundary can overlap a later valid match.
            query.chars().collect()
        } else {
            query.chars().flat_map(char::to_lowercase).collect()
        };
        // Knuth-Morris-Pratt: on a mismatch, reuse the longest matching prefix
        // instead of rescanning the same characters at every possible start.
        let mut prefix = vec![0; needle.len()];
        for i in 1..needle.len() {
            prefix[i] = advance(&needle, &prefix, prefix[i - 1], needle[i]);
        }
        Self {
            query,
            match_case,
            whole_word,
            needle,
            prefix,
            starts: VecDeque::new(),
        }
    }

    /// Return the first matching range, if any.
    pub fn first(&mut self, text: &str) -> Option<Range<usize>> {
        let mut found = None;
        self.visit(text, |range| {
            found = Some(range);
            false
        });
        found
    }

    /// Stop as soon as the consumer returns false, without materializing every hit.
    pub fn visit(&mut self, text: &str, emit: impl FnMut(Range<usize>) -> bool) {
        self.visit_range(text, 0..text.len(), emit);
    }

    /// Emit offsets relative to the requested slice. Word boundaries always
    /// see the original neighboring characters, even outside the selection.
    ///
    /// # Panics
    ///
    /// Panics for invalid UTF-8 slice bounds with a nonempty query.
    pub fn visit_range(
        &mut self,
        source: &str,
        bounds: Range<usize>,
        mut emit: impl FnMut(Range<usize>) -> bool,
    ) {
        if self.query.is_empty() {
            return;
        }
        let base = bounds.start;
        let text = &source[bounds];
        let accept = |range: &Range<usize>| {
            !self.whole_word || word_boundaries(source, &(base + range.start..base + range.end))
        };
        let n = self.needle.len();
        if n == 0 {
            for (at, s) in text.match_indices(self.query) {
                let range = at..at + s.len();
                if !emit(range) {
                    break;
                }
            }
            return;
        }
        let resume = if self.whole_word && text.len() != source.len() {
            // The short-query filter checks boundaries within its input.
            // Use the full boundary predicate above for partial words.
            0
        } else {
            let Some(resume) = self.filter_initial(text, &mut emit) else {
                return;
            };
            resume
        };
        let mut matched = 0;
        if text[resume..].is_ascii() {
            if !self.match_case
                && !self.whole_word
                && (5..=4096).contains(&n)
                && self.query.is_ascii()
                && text.len() - resume >= 1024
            {
                folded_ascii(text, resume, self.query, emit);
                return;
            }
            if n == 1 && !self.match_case && !self.whole_word {
                let target = self.needle[0];
                for (i, byte) in text.as_bytes()[resume..].iter().enumerate() {
                    let at = resume + i;
                    if byte.to_ascii_lowercase() as char == target && !emit(at..at + 1) {
                        break;
                    }
                }
                return;
            }
            // On ASCII input character and byte positions agree.
            for (i, byte) in text[resume..].bytes().enumerate() {
                let i = i + resume;
                let ch = if self.match_case {
                    byte
                } else {
                    byte.to_ascii_lowercase()
                };
                matched = advance(&self.needle, &self.prefix, matched, ch as char);
                if matched == n {
                    let range = i + 1 - n..i + 1;
                    if accept(&range) {
                        if !emit(range) {
                            return;
                        }
                        matched = 0;
                    } else {
                        matched = self.prefix[n - 1];
                    }
                }
            }
            return;
        }

        self.starts.clear();
        let mut consume = |ch, start: Option<usize>, end: Option<usize>| {
            matched = advance(&self.needle, &self.prefix, matched, ch);
            if matched == 0 {
                return true;
            }
            if self.starts.len() == n {
                self.starts.pop_front();
            }
            self.starts.push_back(start);
            if matched == n {
                matched = self.prefix[n - 1];
                if let (Some(&Some(first)), Some(last)) = (self.starts.front(), end) {
                    let range = first..last;
                    if accept(&range) {
                        matched = 0;
                        return emit(range);
                    }
                }
            }
            true
        };
        for (at, original) in text[resume..].char_indices() {
            let at = at + resume;
            let end = at + original.len_utf8();
            if self.match_case || original.is_ascii() {
                let ch = if self.match_case {
                    original
                } else {
                    original.to_ascii_lowercase()
                };
                if !consume(ch, Some(at), Some(end)) {
                    return;
                }
            } else {
                let mut start = Some(at);
                let mut lower = original.to_lowercase().peekable();
                while let Some(ch) = lower.next() {
                    let end = lower.peek().is_none().then_some(end);
                    if !consume(ch, start.take(), end) {
                        return;
                    }
                }
            }
        }
    }

    /// Skip spans without the ASCII initial of a short case-insensitive
    /// query. Return the first byte left for KMP, or None when finished.
    fn filter_initial(
        &self,
        text: &str,
        emit: &mut impl FnMut(Range<usize>) -> bool,
    ) -> Option<usize> {
        let initial = self.query.as_bytes()[0];
        if self.match_case || self.query.len() > 32 || !initial.is_ascii() {
            return Some(0);
        }
        let first = initial.to_ascii_lowercase();
        let second = initial.to_ascii_uppercase();
        // For i and k also check the leading UTF-8 bytes of İ and K. All
        // candidates (including unrelated scalars) start on a UTF-8 boundary.
        let extra = match first {
            b'i' => Some("İ".as_bytes()[0]),
            b'k' => Some("K".as_bytes()[0]),
            _ => None,
        };
        if let Some(third) = extra {
            self.candidates(
                text,
                memchr3_iter(first, second, third, text.as_bytes()),
                emit,
            )
        } else {
            self.candidates(text, memchr2_iter(first, second, text.as_bytes()), emit)
        }
    }

    fn candidates(
        &self,
        text: &str,
        positions: impl Iterator<Item = usize>,
        emit: &mut impl FnMut(Range<usize>) -> bool,
    ) -> Option<usize> {
        let mut next = 0;
        let query = self.query.as_bytes();
        for (checked, at) in positions.enumerate() {
            if at < next {
                continue;
            }
            // Resume at a character boundary after the last accepted hit.
            // KMP avoids trying every prefix in highly repetitive text.
            if checked >= 16 && at / 6 < checked {
                return Some(at);
            }
            let bytes = &text.as_bytes()[at..];
            let end = if bytes
                .get(..query.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(query))
            {
                at + query.len()
            } else if !bytes[..bytes.len().min(query.len())].is_ascii() || !query.is_ascii() {
                let Some(len) = lowercase_prefix(&text[at..], &self.needle) else {
                    continue;
                };
                at + len
            } else {
                continue;
            };
            if !self.whole_word || word_boundaries(text, &(at..end)) {
                if !emit(at..end) {
                    return None;
                }
                next = end;
            }
        }
        None
    }
}

/// Search a bounded lowercase copy when a common prefix defeats the filter.
/// Adjacent blocks overlap by one less than the query length. If a hit crosses
/// the boundary, start after that hit to keep the results non-overlapping.
fn folded_ascii(
    text: &str,
    mut start: usize,
    query: &str,
    mut emit: impl FnMut(Range<usize>) -> bool,
) {
    const BLOCK: usize = 32 * 1024;
    let pattern = query.to_ascii_lowercase();
    let finder = memchr::memmem::Finder::new(&pattern);
    let width = BLOCK + pattern.len() - 1;
    let mut window = Vec::with_capacity(width.min(text.len() - start));
    while start < text.len() {
        window.clear();
        window.extend_from_slice(&text.as_bytes()[start..text.len().min(start + width)]);
        window.make_ascii_lowercase();
        let mut next = start + BLOCK;
        for offset in finder.find_iter(&window) {
            let at = start + offset;
            let end = at + pattern.len();
            if !emit(at..end) {
                return;
            }
            next = next.max(end);
        }
        start = next;
    }
}

fn caseless(c: char) -> bool {
    c.to_lowercase().eq([c]) && c.to_uppercase().eq([c])
}

/// Verify a candidate whose spelling may change length on lowercasing.
/// Finishing halfway through a lowercase expansion is not a match.
fn lowercase_prefix(text: &str, mut needle: &[char]) -> Option<usize> {
    for (at, c) in text.char_indices() {
        for lower in c.to_lowercase() {
            let (&expected, rest) = needle.split_first()?;
            if lower != expected {
                return None;
            }
            needle = rest;
        }
        if needle.is_empty() {
            return Some(at + c.len_utf8());
        }
    }
    None
}

fn advance(needle: &[char], prefix: &[usize], mut matched: usize, ch: char) -> usize {
    while matched != 0 && needle[matched] != ch {
        matched = prefix[matched - 1];
    }
    matched + usize::from(needle[matched] == ch)
}

fn word_boundaries(text: &str, range: &Range<usize>) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !text[..range.start].chars().next_back().is_some_and(word)
        && !text[range.end..].chars().next().is_some_and(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_lowercase_respects_fast_path_assumptions() {
        for c in (0..=char::MAX as u32).filter_map(char::from_u32) {
            let first = c.to_lowercase().next().unwrap();
            if first != c {
                assert!(!caseless(first), "{c:?} lowers to {first:?}");
            }
            if !c.is_ascii() && first.is_ascii() {
                assert!(
                    matches!((c, first), ('İ', 'i') | ('K', 'k')),
                    "{c:?} lowers to {first:?}"
                );
            }
        }
    }

    #[test]
    fn folded_windows_preserve_crossing_matches_and_early_exit() {
        for size in [5, 9, 32, 33, 65, 257, 4096, 4097] {
            let query = format!("{}B", "A".repeat(size - 1));
            for gap in [0, 1, 17, size / 2, size - 1] {
                let text = format!(
                    "{}b{}b{}b{}b",
                    "a".repeat(32768 + gap),
                    "A".repeat(size - 1),
                    "A".repeat(65536 + gap),
                    "a".repeat(size),
                );
                let expected: Vec<_> = text
                    .to_ascii_uppercase()
                    .match_indices(&query)
                    .map(|(at, _)| at..at + size)
                    .collect();
                let mut matcher = Matcher::new(&query, false, false);
                assert_eq!(matcher.first(&text), expected.first().cloned());
                assert_eq!(find_all(&text, &query, false, false), expected);
            }
            let text = "a".repeat(100_077);
            let query = "A".repeat(size);
            let hits = find_all(&text, &query, false, false);
            assert_eq!(hits.len(), text.len() / size);
            assert!(
                hits.iter()
                    .enumerate()
                    .all(|(i, r)| *r == (i * size..(i + 1) * size))
            );
        }
    }

    #[test]
    fn switching_from_candidates_to_kmp_keeps_offsets_and_boundaries() {
        let text = format!("a aa x{}a aa a İ Aa", "a".repeat(100));
        for query in ["a", "Aa", "A a", "a i\u{307}"] {
            for whole in [false, true] {
                compare_with_reference(&text, query, false, whole);
            }
        }
        // Ā and € share a leading UTF-8 byte with İ and K respectively.
        let text = format!("{} Āk İ i\u{307} €K Ґ", "€K Āi İK".repeat(100));
        for query in ["K", "i", "i\u{307}", "k i", "i\u{307}k"] {
            for whole in [false, true] {
                compare_with_reference(&text, query, false, whole);
            }
        }
    }

    #[test]
    fn fast_search_accepts_mixed_case_across_byte_length_changes() {
        for (text, query, expected) in [
            (
                "Straße straße STRAẞE",
                "sTraße",
                vec!["Straße", "straße", "STRAẞE"],
            ),
            ("AaKaK", "ak", vec!["aK", "aK"]),
            ("aKaK", "aK", vec!["aK", "aK"]),
            ("xİxixI", "xi", vec!["xi", "xI"]),
            ("xİxi\u{307}xI", "xİ", vec!["xİ", "xi\u{307}"]),
            ("xİxi\u{307}xI", "xi\u{307}", vec!["xİ", "xi\u{307}"]),
            ("中文程序中文", "中文", vec!["中文", "中文"]),
        ] {
            let ranges = find_all(text, query, false, false);
            assert_eq!(
                ranges.into_iter().map(|r| &text[r]).collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn lowered_matches_must_start_and_end_on_original_character_boundaries() {
        let text = "AİiKKẞß中İ";
        for (query, expected) in [
            ("i", vec!["i"]),
            ("i\u{307}", vec!["İ", "İ"]),
            ("\u{307}", vec![]),
            ("k", vec!["K", "K"]),
            ("ß", vec!["ẞ", "ß"]),
            ("中İ", vec!["中İ"]),
        ] {
            let found = find_all(text, query, false, false);
            assert_eq!(
                found.into_iter().map(|r| &text[r]).collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(find_all("K", "K", false, false), vec![0..1]);
        assert_eq!(
            find_all("aaaaaa", "aa", false, false),
            vec![0..2, 2..4, 4..6]
        );
        for case in [true, false] {
            assert_eq!(find_all("xfoo foo foo", "foo foo", case, true), vec![5..12]);
        }
    }

    #[test]
    fn a_query_can_be_reused_after_an_early_exit() {
        let mut matcher = Matcher::new("aab", false, false);
        assert_eq!(matcher.first("中aaAaBaaB"), Some(5..8));
        assert_eq!(matcher.first("中b"), None);
        assert_eq!(matcher.first("aaaab"), Some(2..5));
        assert_eq!(matcher.first("AaB中"), Some(0..3));
    }

    fn compare_with_reference(text: &str, query: &str, case: bool, whole: bool) {
        let fold = |s: &str| {
            if case {
                s.to_owned()
            } else {
                s.chars().flat_map(char::to_lowercase).collect()
            }
        };
        let target = fold(query);
        let mut expected = Vec::new();
        let mut at = 0;
        for (start, _) in text.char_indices() {
            if start < at {
                continue;
            }
            for (offset, c) in text[start..].char_indices() {
                let range = start..start + offset + c.len_utf8();
                let s = fold(&text[range.clone()]);
                if s == target && (!whole || word_boundaries(text, &range)) {
                    at = range.end;
                    expected.push(range);
                    break;
                }
                if !target.starts_with(&s) {
                    break;
                }
            }
        }
        assert_eq!(
            find_all(text, query, case, whole),
            expected,
            "{text:?} / {query:?}, case={case}, whole={whole}"
        );
    }

    #[test]
    fn literal_search_matches_a_simple_unicode_reference() {
        let alphabet = [
            ' ', 'a', 'a', 'A', '_', '中', 'İ', 'i', '\u{307}', 'K', 'K', 'k', 'ß', 'ẞ', 'Ā', '€',
            'İ', 'Σ', 'σ', 'ς', '🐶', 'あ',
        ];
        let mut seed = 563u32;
        let mut next = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            alphabet[(seed >> 8) as usize % alphabet.len()]
        };
        for _ in 0..240 {
            let text: String = (0..28).map(|_| next()).collect();
            for n in [1, 2, 3, 5] {
                let random: String = (0..n).map(|_| next()).collect();
                let present: String = text.chars().skip(n).take(n).collect();
                for query in [&random, &present] {
                    for case in [true, false] {
                        for whole in [true, false] {
                            compare_with_reference(&text, query, case, whole);
                        }
                    }
                }
            }
        }
    }
}
