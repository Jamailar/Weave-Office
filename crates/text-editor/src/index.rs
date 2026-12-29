//! Bridge UTF-8 byte offsets used by the editor and character offsets used
//! by egui. Build lazily and maintain the line starts alongside each edit.

use std::cell::OnceCell;
use std::ops::Range;

pub(super) struct LineIndex {
    /// (byte, character) at the start of each logical line.
    starts: Vec<(usize, usize)>,
    chars: usize,
    words: OnceCell<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![(0, 0)];
        let mut chars = 0;
        let mut last = 0;
        for i in memchr::memchr_iter(b'\n', text.as_bytes()) {
            chars += text[last..=i].chars().count();
            last = i + 1;
            starts.push((last, chars));
        }
        Self {
            starts,
            chars: chars + text[last..].chars().count(),
            words: OnceCell::new(),
        }
    }

    /// Called with the old buffer, immediately before replacing a valid range.
    /// Starts follow their newline: the one at range.start stays and one at
    /// range.end is removed when the preceding newline is deleted.
    pub fn replace(&mut self, text: &str, range: Range<usize>, inserted: &str) {
        self.words.take();
        let first = self.line_of(range.start) + 1;
        let past = self.line_of(range.end) + 1;
        let at = inserted
            .contains('\n')
            .then(|| self.char_at(text, range.start));
        let removed_chars = text[range.clone()].chars().count();
        let added_chars = inserted.chars().count();
        self.chars = self.chars - removed_chars + added_chars;
        if range.len() != inserted.len() || removed_chars != added_chars {
            for (byte, ch) in &mut self.starts[past..] {
                *byte = *byte - range.len() + inserted.len();
                *ch = *ch - removed_chars + added_chars;
            }
        }
        if let Some(mut chars) = at {
            let mut last = 0;
            let new_lines = memchr::memchr_iter(b'\n', inserted.as_bytes()).map(|i| {
                chars += inserted[last..=i].chars().count();
                last = i + 1;
                (range.start + last, chars)
            });
            self.starts.splice(first..past, new_lines);
        } else if first != past {
            self.starts.drain(first..past);
        }
    }

    pub fn words(&self, text: &str) -> usize {
        *self.words.get_or_init(|| crate::ui::word_count(text))
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn line_start(&self, text: &str, line: usize) -> usize {
        self.starts.get(line).map_or(text.len(), |&(byte, _)| byte)
    }

    pub fn line_of(&self, at: usize) -> usize {
        self.starts.partition_point(|&(byte, _)| byte <= at) - 1
    }

    pub fn line_column(&self, text: &str, at: usize) -> (usize, usize) {
        let line = self.line_of(at);
        let column = self.char_in_line(text, line, at);
        (line + 1, column + 1)
    }

    pub fn char_at(&self, text: &str, at: usize) -> usize {
        if text.len() == self.chars {
            return at.min(text.len());
        }
        let line = self.line_of(at);
        self.starts[line].1 + self.char_in_line(text, line, at)
    }

    pub fn byte_at(&self, text: &str, index: usize) -> usize {
        if text.len() == self.chars {
            return index.min(text.len());
        }
        let line = self.starts.partition_point(|&(_, ch)| ch <= index) - 1;
        let (byte, ch) = self.starts[line];
        if self.ascii_line(text, line) {
            byte + (index.min(self.chars) - ch)
        } else {
            byte + crate::byte_of_char(&text[byte..], index - ch)
        }
    }

    fn char_in_line(&self, text: &str, line: usize, at: usize) -> usize {
        let byte = self.starts[line].0;
        let offset = at.min(text.len()) - byte;
        if self.ascii_line(text, line) {
            offset
        } else {
            crate::char_of_byte(&text[byte..], offset)
        }
    }

    fn ascii_line(&self, text: &str, line: usize) -> bool {
        let (byte, ch) = self.starts[line];
        let (end, count) = self
            .starts
            .get(line + 1)
            .copied()
            .unwrap_or((text.len(), self.chars));
        end - byte == count - ch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacements_preserve_line_starts_counts_and_lookup_boundaries() {
        for old in [
            "",
            "\n",
            "\n\n",
            "abc\n",
            "a中\n\nb文\n🦀e\u{301}",
            "测试\nabc\n🦀",
        ] {
            let offsets: Vec<_> = old
                .char_indices()
                .map(|(i, _)| i)
                .chain([old.len()])
                .collect();
            for (i, &start) in offsets.iter().enumerate() {
                for &end in &offsets[i..] {
                    for insert in ["", "abc", "\n", "🦀\n\nb", "中文", "\n\n", "e\u{301}"] {
                        let mut index = LineIndex::new(old);
                        index.words(old);
                        index.replace(old, start..end, insert);
                        let mut new = old.to_owned();
                        new.replace_range(start..end, insert);
                        let expected = LineIndex::new(&new);
                        assert_eq!(index.starts, expected.starts);
                        assert_eq!(index.chars, new.chars().count());
                        assert_eq!(index.words(&new), expected.words(&new));
                        for at in 0..=new.len() + 1 {
                            assert_eq!(index.byte_at(&new, at), crate::byte_of_char(&new, at));
                            assert_eq!(index.char_at(&new, at), crate::char_of_byte(&new, at));
                            assert_eq!(
                                index.line_column(&new, at),
                                crate::edit::line_column(&new, new.floor_char_boundary(at))
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn matches_sequential_conversions_at_every_offset() {
        for text in ["", "\n\n", "a中\nb文c\n\n🦀\ne\u{301}\n", "abc\n1234"] {
            let lines = LineIndex::new(text);
            for at in 0..=text.len() + 2 {
                assert_eq!(lines.char_at(text, at), crate::char_of_byte(text, at));
                assert_eq!(lines.byte_at(text, at), crate::byte_of_char(text, at));
                assert_eq!(
                    lines.line_column(text, at),
                    crate::edit::line_column(text, text.floor_char_boundary(at))
                );
                assert_eq!(
                    lines.line_start(text, at),
                    crate::edit::offset_of_line(text, at + 1)
                );
            }
        }
    }
}
