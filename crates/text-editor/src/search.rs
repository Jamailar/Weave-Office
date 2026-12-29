//! Literal search shared by Find, Replace All and the folder sidebar.
//! Matches are non-overlapping byte ranges in the *original* UTF-8 text.

use memchr::memchr2_iter;
use std::collections::VecDeque;
use std::ops::Range;

/// Preserve the public `edit::find_all` limit for callers requesting a vector.
pub(crate) const MATCH_LIMIT: usize = 100_000;

pub(crate) struct Matcher<'a> {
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
    pub(crate) fn new(query: &'a str, match_case: bool, whole_word: bool) -> Self {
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

    pub(crate) fn first(&mut self, text: &str) -> Option<Range<usize>> {
        let mut found = None;
        self.visit(text, |range| {
            found = Some(range);
            false
        });
        found
    }

    /// Stop as soon as the consumer returns false, without materializing every hit.
    pub(crate) fn visit(&mut self, text: &str, mut emit: impl FnMut(Range<usize>) -> bool) {
        if self.query.is_empty() {
            return;
        }
        let accept = |range: &Range<usize>| !self.whole_word || word_boundaries(text, range);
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
        // Short needles with an ASCII initial can skip whole blocks of unrelated
        // text. Stop retrying if the query is long or its initial is too common.
        let mut resume = 0;
        if !self.match_case
            && self.query.len() <= 32
            && let Some(&initial) = self.query.as_bytes().first()
            && initial.is_ascii()
            // These two initials can also originate in K and İ respectively.
            && match initial.to_ascii_lowercase() {
                b'k' => !text.contains('K'),
                b'i' => !text.contains('İ'),
                _ => true,
            }
        {
            let mut next = 0;
            for (checked, at) in memchr2_iter(
                initial.to_ascii_lowercase(),
                initial.to_ascii_uppercase(),
                text.as_bytes(),
            )
            .enumerate()
            {
                if at < next {
                    continue;
                }
                // Stop filtering if the initial is too frequent. The current
                // candidate is a character boundary after the last emitted hit.
                if checked >= 16 && at / 6 < checked {
                    resume = at;
                    break;
                }
                let bytes = &text.as_bytes()[at..];
                let end = if bytes
                    .get(..self.query.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(self.query.as_bytes()))
                {
                    at + self.query.len()
                } else if !bytes[..bytes.len().min(self.query.len())].is_ascii()
                    || !self.query.is_ascii()
                {
                    let Some(len) = lowercase_prefix(&text[at..], &self.needle) else {
                        continue;
                    };
                    at + len
                } else {
                    continue;
                };
                if accept(&(at..end)) {
                    if !emit(at..end) {
                        return;
                    }
                    next = end;
                }
            }
            if resume == 0 {
                return;
            }
        }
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
    use crate::edit::find_all;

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
                let mut filter = Matcher::new(query, false, whole);
                let mut expected = Vec::new();
                let lower: String = text.chars().flat_map(char::to_lowercase).collect();
                let mut from = 0;
                for (i, _) in lower.char_indices() {
                    if i < from || !lower[i..].starts_with(&query.to_lowercase()) {
                        continue;
                    }
                    let end = i + query.len();
                    if !whole || word_boundaries(&lower, &(i..end)) {
                        from = end;
                        let original =
                            |at: usize| at - usize::from(lower[..at].contains('\u{307}'));
                        expected.push(original(i)..original(end));
                    }
                }
                let mut found = Vec::new();
                filter.visit(&text, |r| {
                    found.push(r);
                    true
                });
                assert_eq!(found, expected, "{query:?} / whole {whole}");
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

    #[test]
    fn literal_search_matches_a_simple_unicode_reference() {
        let mut seed = 563u32;
        let mut next = || {
            let alphabet = [
                ' ', 'a', 'a', 'A', '_', '中', 'İ', 'i', '\u{307}', 'K', 'K', 'k',
            ];
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            alphabet[seed as usize % alphabet.len()]
        };
        for _ in 0..120 {
            let text: String = (0..18).map(|_| next()).collect();
            let queries: Vec<String> = [1, 2, 3, 5]
                .map(|n| (0..n).map(|_| next()).collect())
                .into();
            for case in [true, false] {
                let fold = |s: &str| {
                    if case {
                        s.to_owned()
                    } else {
                        s.chars().flat_map(char::to_lowercase).collect()
                    }
                };
                for whole in [true, false] {
                    for query in &queries {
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
                                if s == target && (!whole || word_boundaries(&text, &range)) {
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
                            find_all(&text, query, case, whole),
                            expected,
                            "{text:?} / {query:?}"
                        );
                    }
                }
            }
        }
    }
}
