//! Keep exact normalized source and line boundaries. Most rows do not
//! need a label or layout until they are actually visible.
use super::*;
use std::{collections::HashMap, ops::Range};

pub(super) struct Document {
    pub text: String,
    pub format: Format,
    // One extra offset for EOF handles empty inputs and insertions at EOF.
    starts: Vec<usize>,
    long: HashMap<usize, Row>,
}

pub(super) struct Group {
    pub lines: [Range<usize>; 2],
    pub shortened: bool,
}

impl Document {
    fn new(text: &str, format: Format, lines: &[&str]) -> Self {
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut offset = 0;
        starts.push(offset);
        for line in lines {
            offset += line.len();
            starts.push(offset);
        }
        debug_assert_eq!(offset, text.len());
        Self {
            text: text.to_owned(),
            format,
            starts,
            long: HashMap::new(),
        }
    }

    pub fn bytes(&self, lines: &Range<usize>) -> Range<usize> {
        self.starts[lines.start]..self.starts[lines.end]
    }

    fn line(&self, index: usize) -> &str {
        &self.text[self.bytes(&(index..index + 1))]
    }

    #[cfg(test)]
    pub fn prepared(&self) -> usize {
        self.long.len()
    }
}

fn sample(number: usize, text: &str, other: &str) -> (Row, bool) {
    let (label, changed, shortened) = excerpt(text, other);
    (
        Row {
            number,
            label,
            changed,
        },
        shortened,
    )
}

impl Comparison {
    pub(super) fn between(
        (a, left_format): (&str, Format),
        (b, right_format): (&str, Format),
    ) -> Result<Self, &'static str> {
        let left = diff::lines(a).ok_or(TOO_LARGE)?;
        let right = diff::lines(b).ok_or(TOO_LARGE)?;
        let mut docs = [
            Document::new(a, left_format, &left),
            Document::new(b, right_format, &right),
        ];
        let groups = diff::compare(&left, &right)
            .into_iter()
            .map(|change| {
                let lines = [change.local, change.disk];
                let input = [&left[lines[0].clone()], &right[lines[1].clone()]];
                let mut shortened = false;
                // A single minified line can be several MiB. Read long pairs
                // once, never on consecutive frames when scrolling or resizing.
                for side in 0..2 {
                    for (i, text) in input[side].iter().enumerate() {
                        let other = input[1 - side].get(i).copied().unwrap_or("");
                        if text.len().max(other.len()) > MAX_CHARS {
                            let n = lines[side].start + i;
                            let (row, short) = sample(n + 1, text, other);
                            docs[side].long.insert(n, row);
                            shortened |= short;
                        }
                    }
                }
                Group { lines, shortened }
            })
            .collect();
        Ok(Self {
            docs,
            groups,
            index: 0,
            scroll: Default::default(),
            confirming: false,
        })
    }

    pub(super) fn row(&self, group: &Group, side: usize, offset: usize) -> Row {
        let index = group.lines[side].start + offset;
        let doc = &self.docs[side];
        if let Some(row) = doc.long.get(&index) {
            return row.clone();
        }
        let other = &group.lines[1 - side];
        let text = if offset < other.len() {
            self.docs[1 - side].line(other.start + offset)
        } else {
            ""
        };
        sample(index + 1, doc.line(index), text).0
    }
}
