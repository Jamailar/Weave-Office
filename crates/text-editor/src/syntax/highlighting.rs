//! Syntax colors for an editor that lays out only part of a document.
//! The lexer always sees the full text, and stops between complete tokens.

use super::{Cursor, Family, Language, Token, code, highlight};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Highlighting {
    spans: Vec<(Range<usize>, Token)>,
    language: Option<&'static Language>,
    cursor: Cursor,
}

impl Highlighting {
    pub fn clear(&mut self) {
        self.spans.clear();
        self.cursor = Cursor::default();
        self.language = None;
    }

    pub fn reset(&mut self, language: &'static Language, text: &str, previous: Option<&str>) {
        if !matches!(language.family, Family::Code | Family::Json) {
            self.clear();
            highlight(language, text, 0, &mut self.spans);
            self.spans.sort_by_key(|(r, _)| r.start);
            return;
        }
        let (byte, keep) = match (self.language, previous) {
            (Some(old), Some(source)) if old.name == language.name => {
                self.prefix(language, source, text)
            }
            _ => (0, 0),
        };
        self.language = Some(language);
        self.spans.truncate(keep);
        self.cursor = Cursor {
            byte,
            mid_line: false,
        };
    }

    /// Retain complete lines before an edit. If a block comment, multiline
    /// string, or other token crosses the boundary, rewind to its opening
    /// line. Equality at the end also matters for unterminated tokens.
    fn prefix(&self, language: &Language, source: &str, text: &str) -> (usize, usize) {
        // Compare whole byte blocks, then back up to an actual line boundary.
        const BLOCK: usize = 4096;
        let same = source.as_bytes()[..self.cursor.byte]
            .chunks_exact(BLOCK)
            .zip(text.as_bytes().chunks_exact(BLOCK))
            .take_while(|(old, new)| old == new)
            .count()
            * BLOCK;
        if same == 0 {
            return (0, 0);
        }
        let prefix = &text.as_bytes()[..same - 1];
        // Rust's escape/lifetime disambiguation can search beyond the
        // previous newline for a closing quote, including in incomplete code.
        if language.name == "Rust" && memchr::memmem::find(prefix, b"'\\").is_some() {
            return (0, 0);
        }
        let mut before = prefix.len();
        while let Some(eol) = memchr::memrchr(b'\n', &prefix[..before]) {
            let next = eol + 1;
            let count = self.spans.partition_point(|(r, _)| r.start < next);
            if count == 0 || self.spans[count - 1].0.end < next {
                return (next, count);
            }
            before = self.spans[count - 1].0.start;
        }
        (0, 0)
    }

    pub fn through(&mut self, text: &str, end: usize) -> &[(Range<usize>, Token)] {
        if let Some(language) = self.language
            && self.cursor.byte < end
        {
            code(language, text, 0, &mut self.spans, &mut self.cursor, end);
        }
        &self.spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::LANGUAGES;

    fn complete(language: &Language, text: &str) -> Vec<(Range<usize>, Token)> {
        let mut spans = Vec::new();
        highlight(language, text, 0, &mut spans);
        spans.sort_by_key(|(range, _)| range.start);
        spans
    }

    #[test]
    fn resuming_at_every_character_matches_whole_file_highlighting() {
        let text = concat!(
            "// 示例\nlet item = 'a'; let s = \"值\";\n",
            "    #include <foo>\n  #[derive(\nClone)]\npub fn foo<'a>() {}\n",
            "/* start\n  keyword := 123.0e-2;\n end */ 42;\n",
            "const s = `multi\nline`; \"\"\"other\nend\"\"\";\n",
            "call (item)\n\t# echo ${VAR}\n @foo.bar\n",
            "{\"key\"  :true, \"X\" : -10}\n",
            "unterminated /* 跨行\n",
        );
        for lang in LANGUAGES {
            if !matches!(lang.family, Family::Code | Family::Json) {
                continue;
            }
            let all = complete(lang, text);
            let mut colors = Highlighting::default();
            colors.reset(lang, text, None);
            for (i, c) in text.char_indices() {
                let through = i + c.len_utf8();
                let loaded = colors.through(text, through);
                let count = all.partition_point(|(r, _)| r.start < through);
                assert_eq!(loaded, &all[..count], "{} at {through}", lang.name);
            }
            assert_eq!(colors.through(text, text.len()), all);
        }
    }

    #[test]
    fn distant_edits_reuse_complete_lines_and_rewind_multiline_tokens() {
        let lang = Language::for_path("sample.rs");
        let prefix = "let value = next(123);\n".repeat(500);
        let body = format!("/* comment\n{}*/\n", "line\n".repeat(2000));
        let original = format!("{prefix}{body}{}", "let value = 10;\n".repeat(800));
        let mut colors = Highlighting::default();
        colors.reset(lang, &original, None);
        colors.through(&original, 128);
        assert!(colors.cursor.byte < 256);
        colors.through(&original, original.len());
        let mut changed = original.clone();
        changed.insert_str(prefix.len() + 8400, "*/ let 变更 = true;\n");
        colors.reset(lang, &changed, Some(&original));
        assert_eq!(colors.cursor.byte, prefix.len());
        assert_eq!(
            colors.through(&changed, changed.len()),
            complete(lang, &changed)
        );

        let appended = format!("{changed}fn main() {{}}");
        colors.reset(lang, &appended, Some(&changed));
        assert!(colors.cursor.byte > prefix.len() + body.len());
        assert_eq!(
            colors.through(&appended, appended.len()),
            complete(lang, &appended)
        );
    }

    #[test]
    fn incomplete_tokens_and_changes_of_language_do_not_reuse_stale_ranges() {
        let rust = Language::for_path("demo.rs");
        let prefix = "let n = 1;\n".repeat(1100);
        let mut colors = Highlighting::default();
        for opener in ["/*", "#[", "'\\", "'"] {
            let old = format!("{prefix}{opener}\n{}", "foo\n".repeat(1400));
            let changed = format!("{old}' ] */ let x = 1;\n");
            colors.reset(rust, &old, None);
            colors.through(&old, old.len());
            colors.reset(rust, &changed, Some(&old));
            assert_eq!(
                colors.through(&changed, changed.len()),
                complete(rust, &changed)
            );
            let python = Language::for_path("demo.py");
            colors.reset(python, &changed, Some(&changed));
            assert_eq!(
                colors.through(&changed, changed.len()),
                complete(python, &changed)
            );
        }
    }
}
