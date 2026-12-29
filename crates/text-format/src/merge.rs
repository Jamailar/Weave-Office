//! Three-way review of LF-normalized source. Every changed region is
//! expressed in all three coordinate systems. No conflict markers are ever
//! inserted into user content, including when the source itself is code.

use super::{LineEnding, MixedLines, diff};
use std::ops::Range;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Local,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Local,
    Disk,
    Identical,
    Conflict,
}

#[derive(Debug)]
pub struct Region {
    pub base: Range<usize>,
    pub local: Range<usize>,
    pub disk: Range<usize>,
    pub kind: Kind,
    choice: Option<Side>,
}

impl Region {
    pub fn choice(&self) -> Option<Side> {
        self.choice
    }
}

#[derive(Debug)]
struct Source {
    text: String,
    starts: Vec<usize>,
}

impl Source {
    fn new(text: String) -> Self {
        let mut starts = vec![0];
        let mut pos = 0;
        for line in text.split_inclusive('\n') {
            pos += line.len();
            starts.push(pos);
        }
        Self { text, starts }
    }

    fn slice(&self, lines: &Range<usize>) -> &str {
        &self.text[self.starts[lines.start]..self.starts[lines.end]]
    }
}

#[derive(Debug)]
pub struct Plan {
    base: Source,
    local: Source,
    disk: Source,
    regions: Vec<Region>,
    unresolved: usize,
}

impl Plan {
    /// All three sources are subject to the same size and line limits as
    /// the two-way viewer. Own them so decisions cannot outlive the review.
    pub fn new(base: String, local: String, disk: String) -> Option<Self> {
        let regions = group(
            diff::lines(&base)?,
            diff::lines(&local)?,
            diff::lines(&disk)?,
        );
        let unresolved = regions.iter().filter(|r| r.choice.is_none()).count();
        Some(Self {
            base: Source::new(base),
            local: Source::new(local),
            disk: Source::new(disk),
            regions,
            unresolved,
        })
    }

    pub fn matches(&self, base: &str, local: &str) -> bool {
        self.base.text == base && self.local.text == local
    }

    pub fn regions(&self) -> &[Region] {
        &self.regions
    }

    /// The exact base, local and disk text of one region, including any
    /// final separator. An empty slice represents a deletion or insertion.
    pub fn parts(&self, index: usize) -> Option<[&str; 3]> {
        let r = self.regions.get(index)?;
        Some([
            self.base.slice(&r.base),
            self.local.slice(&r.local),
            self.disk.slice(&r.disk),
        ])
    }

    pub fn unresolved(&self) -> usize {
        self.unresolved
    }

    pub fn choose(&mut self, index: usize, side: Side) -> bool {
        let Some(r) = self
            .regions
            .get_mut(index)
            .filter(|r| r.kind == Kind::Conflict)
        else {
            return false;
        };
        if r.choice.replace(side).is_none() {
            self.unresolved -= 1;
        }
        true
    }

    /// Keep local separators on unchanged lines and on corresponding
    /// replacement lines. Additional lines use the local default.
    pub fn resolve(
        &self,
        mixed: Option<&MixedLines>,
        default: LineEnding,
    ) -> Option<(String, Option<MixedLines>)> {
        if self.unresolved != 0 {
            return None;
        }
        let mut out = String::with_capacity(self.local.text.len());
        let mut endings = mixed.map(|_| Vec::new());
        let mut cursor = 0;
        for r in &self.regions {
            if r.choice != Some(Side::Disk) {
                continue;
            }
            out.push_str(self.local.slice(&(cursor..r.local.start)));
            let replacement = self.disk.slice(&r.disk);
            out.push_str(replacement);
            if let (Some(old), Some(new)) = (mixed, &mut endings) {
                let old = old.separators();
                new.extend_from_slice(old.get(cursor..r.local.start)?);
                let count = r.disk.len()
                    - usize::from(!replacement.is_empty() && !replacement.ends_with('\n'));
                let end = r.local.end.min(old.len()).min(r.local.start + count);
                new.extend_from_slice(old.get(r.local.start..end)?);
                new.resize(new.len() + count - (end - r.local.start), default);
            }
            cursor = r.local.end;
        }
        out.push_str(&self.local.text[self.local.starts[cursor]..]);
        if let (Some(old), Some(new)) = (mixed, &mut endings) {
            let old = old.separators();
            new.extend_from_slice(&old[cursor.min(old.len())..]);
        }
        Some((out, endings.map(MixedLines::from_separators)))
    }
}

/// Walk changes in common-base order. An insertion touching either end of
/// a replaced range is deliberately included in the same decision. Taking
/// a replacement that removed a final newline and an independent append at
/// that boundary could silently join two lines.
fn group(base: Vec<&str>, local: Vec<&str>, disk: Vec<&str>) -> Vec<Region> {
    let mut changes = [
        diff::compare(&base, &local).into_iter().peekable(),
        diff::compare(&base, &disk).into_iter().peekable(),
    ];
    let mut result = Vec::new();
    let mut cursor = [0; 3];
    loop {
        let mut start = usize::MAX;
        let mut end = 0;
        let mut removed = [0; 2];
        let mut added = [0; 2];
        let mut insertion_at_end = false;
        while let Some((next, side)) = changes
            .iter_mut()
            .enumerate()
            .filter_map(|(side, items)| Some((items.peek()?.local.start, side)))
            .min()
        {
            let range = &changes[side].peek().unwrap().local;
            if start != usize::MAX
                && (next > end || (next == end && !range.is_empty() && !insertion_at_end))
            {
                break;
            }
            let change = changes[side].next().unwrap();
            start = start.min(change.local.start);
            end = end.max(change.local.end);
            insertion_at_end = change.local.is_empty() && change.local.start == end;
            removed[side] += change.local.len();
            added[side] += change.disk.len();
        }
        if start == usize::MAX {
            break;
        }
        let unchanged = start - cursor[0];
        let side = |i: usize| {
            let first = cursor[i + 1] + unchanged;
            first..first + (end - start - removed[i]) + added[i]
        };
        let a = side(0);
        let b = side(1);
        let (kind, choice) = if local[a.clone()] == disk[b.clone()] {
            (Kind::Identical, Some(Side::Local))
        } else if local[a.clone()] == base[start..end] {
            (Kind::Disk, Some(Side::Disk))
        } else if disk[b.clone()] == base[start..end] {
            (Kind::Local, Some(Side::Local))
        } else {
            (Kind::Conflict, None)
        };
        cursor = [end, a.end, b.end];
        result.push(Region {
            base: start..end,
            local: a,
            disk: b,
            kind,
            choice,
        });
    }
    result
}
