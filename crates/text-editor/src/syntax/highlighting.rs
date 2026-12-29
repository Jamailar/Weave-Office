//! Syntax colors for an editor that lays out only part of a document.
//! The lexer always sees the full text, and stops between complete tokens.

use super::{Cursor, Family, Language, Token, code, highlight};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Highlighting {
    spans: Vec<(Range<usize>, Token)>,
    language: Option<&'static Language>,
    cursor: Cursor,
    independent: Option<bool>,
    row: Vec<(Range<usize>, Token)>,
}

impl Highlighting {
    pub fn clear(&mut self) {
        self.spans.clear();
        self.cursor = Cursor::default();
        self.language = None;
        self.independent = None;
        self.row.clear();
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
        self.independent = None;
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

    /// For a distant visible row we can start at the row itself when this
    /// file contains no constructs that could cross a newline. Keep these
    /// temporary ranges separate from the full-document lexer cursor.
    pub fn row(&mut self, text: &str, range: Range<usize>) -> &[(Range<usize>, Token)] {
        if range.is_empty() {
            return &[];
        }
        if let Some(language) = self.language
            && *self
                .independent
                .get_or_insert_with(|| independent_lines(language, text))
        {
            self.row.clear();
            let start = range.start;
            let line = &text[range];
            code(
                language,
                line,
                start,
                &mut self.row,
                &mut Cursor::default(),
                line.len(),
            );
            return &self.row;
        }
        self.through(text, range.end)
    }
}

/// Keep this conservative and in sync with the multiline paths in `code`.
/// A delimiter inside a comment or string can cause an extra prefix scan.
fn independent_lines(language: &Language, text: &str) -> bool {
    let has = |s: &str| memchr::memmem::find(text.as_bytes(), s.as_bytes()).is_some();
    !(language.block_comment.is_some_and(|(open, _)| has(open))
        || has("\\\n")
        || (language.quotes.contains('`') && text.contains('`'))
        || (language.triple_quotes && (has("\"\"\"") || has("'''")))
        || (language.meta_prefix == Some('#') && (has("#[") || has("#![")))
        || (language.dollar_variables && has("${"))
        || (language.name == "Rust" && text.contains('\'')))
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
    fn jump_to_an_independent_line_skips_the_prefix_and_resets_after_an_edit() {
        let lang = Language::for_path("demo.rs");
        let prefix = "let amount = 21;\n".repeat(12_000);
        let last = "let 合计 = sum(amount);";
        let text = format!("{prefix}{last}");
        let mut colors = Highlighting::default();
        colors.reset(lang, &text, None);
        let row = colors.row(&text, prefix.len()..text.len());
        assert_eq!(row[0], (prefix.len()..prefix.len() + 3, Token::Keyword));
        assert_eq!(colors.cursor.byte, 0);
        let changed = format!("{prefix}/*\n{last}");
        colors.reset(lang, &changed, Some(&text));
        let row = colors.row(&changed, prefix.len() + 3..changed.len());
        assert_eq!(
            row.last(),
            Some(&(prefix.len()..changed.len(), Token::Comment))
        );
        assert_eq!(colors.cursor.byte, changed.len());
    }

    #[test]
    fn check_all_multiline_delimiters_and_line_local_tokens() {
        for (file, text) in [
            ("a.rs", "#![\nderive(Clone)]"),
            ("a.c", "/*\n*/"),
            ("a.lua", "--[[\n]]"),
            ("a.py", "'''\n'''"),
            ("a.py", "\"\"\"\n\"\"\""),
            ("a.js", "`\n`"),
            ("a.cpp", "\"a\\\nb\""),
            ("a.sh", "${a\n}"),
            ("a.rs", "'\\\n'"),
        ] {
            assert!(!independent_lines(Language::for_path(file), text), "{file}");
        }
        let text = "  #include <a.h>\nlet 价格 = item(3); // foobar\n{\"key\": 42}\n";
        for lang in LANGUAGES {
            if !matches!(lang.family, Family::Code | Family::Json) {
                continue;
            }
            assert!(independent_lines(lang, text));
            let mut cache = Highlighting::default();
            cache.reset(lang, text, None);
            let mut rows = vec![];
            let mut at = 0;
            for line in text.split_inclusive('\n') {
                rows.extend_from_slice(cache.row(text, at..at + line.len() - 1));
                at += line.len();
            }
            assert_eq!(rows, complete(lang, text), "{}", lang.name);
            assert_eq!(cache.through(text, text.len()), rows);
        }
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
