//! Random access to the complete list of non-overlapping search hits.
//! Sparse results are ordinary ranges. For dense results, store two bits per
//! source byte (start and last byte) plus counts for seeking by position or
//! ordinal. This also handles matches of different byte lengths, e.g. K and K.

use crate::search::Matcher;
use std::ops::Range;

const WORDS: usize = 8;
const BLOCK: usize = WORDS * 64;

#[derive(Default)]
struct Block {
    // Number of set bits in all preceding blocks.
    before: usize,
    bits: [u64; WORDS],
}

#[derive(Default)]
struct Positions {
    blocks: Vec<Block>,
    count: usize,
}

impl Positions {
    // The matcher reports each position once, in strictly increasing order.
    fn push(&mut self, at: usize) {
        let index = at / BLOCK;
        while self.blocks.len() <= index {
            self.blocks.push(Block {
                before: self.count,
                ..Block::default()
            });
        }
        self.blocks[index].bits[at / 64 % WORDS] |= 1 << (at % 64);
        self.count += 1;
    }

    /// How many positions are strictly before this byte?
    fn rank(&self, byte: usize) -> usize {
        let Some(block) = self.blocks.get(byte / BLOCK) else {
            return self.count;
        };
        let word = byte / 64 % WORDS;
        let prefix = &block.bits[..word];
        let mask = (1u64 << (byte % 64)) - 1;
        block.before
            + prefix
                .iter()
                .map(|bits| bits.count_ones() as usize)
                .sum::<usize>()
            + (block.bits[word] & mask).count_ones() as usize
    }

    fn iter_from_rank(&self, rank: usize) -> impl Iterator<Item = usize> + '_ {
        let block = self
            .blocks
            .partition_point(|b| b.before <= rank)
            .saturating_sub(1);
        let skip = self.blocks.get(block).map_or(0, |b| rank - b.before);
        self.blocks[block..]
            .iter()
            .flat_map(|b| b.bits)
            .enumerate()
            .flat_map(move |(word, mut bits)| {
                let offset = block * BLOCK + word * 64;
                std::iter::from_fn(move || {
                    if bits == 0 {
                        return None;
                    }
                    let byte = offset + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    Some(byte)
                })
            })
            .skip(skip)
    }
}

#[derive(Default)]
pub(super) struct Matches {
    /// Keep the dense index local even for a selection near the end of a
    /// large file. Public lookups use document offsets.
    origin: usize,
    sparse: Vec<Range<usize>>,
    starts: Positions,
    last_bytes: Positions,
}

impl Matches {
    pub fn search(
        text: &str,
        bounds: Range<usize>,
        query: &str,
        match_case: bool,
        whole_word: bool,
    ) -> Self {
        let mut hits = Self {
            origin: bounds.start,
            ..Default::default()
        };
        // Keep short lists cheap. Switch representations when a vector of
        // ranges would cost at least as much as both position indexes.
        let blocks = bounds.len().div_ceil(BLOCK);
        let limit = (2 * blocks * size_of::<Block>() / size_of::<Range<usize>>()).max(256);
        Matcher::new(query, match_case, whole_word).visit_range(text, bounds, |hit| {
            if hits.starts.count == 0 {
                if hits.sparse.len() < limit {
                    hits.sparse.push(hit);
                    return true;
                }
                hits.starts.blocks.reserve_exact(blocks);
                hits.last_bytes.blocks.reserve_exact(blocks);
                for previous in std::mem::take(&mut hits.sparse) {
                    hits.push_dense(previous);
                }
            }
            hits.push_dense(hit);
            true
        });
        hits
    }

    fn push_dense(&mut self, hit: Range<usize>) {
        self.starts.push(hit.start);
        self.last_bytes.push(hit.end - 1);
    }

    pub fn len(&self) -> usize {
        self.sparse.len() + self.starts.count
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Smallest contiguous range containing every match. Use this as one
    /// history entry without copying untouched lines at either end.
    pub fn span(&self) -> Option<Range<usize>> {
        let first = self.get(0)?;
        let last = self.get(self.len() - 1)?;
        Some(first.start..last.end)
    }

    /// First match starting at or after the given caret.
    pub fn starting_at_or_after(&self, byte: usize) -> usize {
        let byte = byte.saturating_sub(self.origin);
        if self.starts.count == 0 {
            self.sparse.partition_point(|m| m.start < byte)
        } else {
            self.starts.rank(byte)
        }
    }

    /// Count matches ending at or before the given caret.
    pub fn ended_by(&self, byte: usize) -> usize {
        let byte = byte.saturating_sub(self.origin);
        if self.starts.count == 0 {
            self.sparse.partition_point(|m| m.end <= byte)
        } else {
            self.last_bytes.rank(byte)
        }
    }

    pub fn get(&self, index: usize) -> Option<Range<usize>> {
        self.iter_from(index).next()
    }

    pub fn iter_from(&self, index: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        let sparse = self.sparse.get(index..).unwrap_or_default();
        let dense = self
            .starts
            .iter_from_rank(index)
            .zip(self.last_bytes.iter_from_rank(index))
            .map(|(start, last)| start..last + 1);
        sparse
            .iter()
            .cloned()
            .chain(dense)
            .map(|r| self.origin + r.start..self.origin + r.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_matches_keep_word_boundaries_and_can_start_inside_a_prior_hit() {
        for case in [false, true] {
            let s = "catalog cat bobcat";
            assert!(Matches::search(s, 0..3, "cat", case, true).is_empty());
            assert!(Matches::search(s, 15..18, "cat", case, true).is_empty());
            assert_eq!(
                Matches::search(s, 8..11, "cat", case, true).get(0),
                Some(8..11)
            );
            assert_eq!(
                Matches::search("aaa", 1..3, "aa", case, false).get(0),
                Some(1..3)
            );
            let s = "前猫 猫 后猫猫";
            assert!(Matches::search(s, 3..6, "猫", case, true).is_empty());
            assert_eq!(
                Matches::search(s, 7..10, "猫", case, true).get(0),
                Some(7..10)
            );
        }
    }

    #[test]
    fn dense_scope_allocates_for_selection_and_reports_absolute_document_ranges() {
        let offset = 1 << 20;
        let s = "a".repeat(offset) + &"KK".repeat(800) + "kk";
        let hits = Matches::search(&s, offset..offset + 3200, "k", false, false);
        assert_eq!(hits.len(), 1600);
        assert_eq!(hits.starts.blocks.len(), 3200usize.div_ceil(BLOCK));
        assert_eq!(hits.ended_by(offset - 9), 0);
        assert_eq!(hits.ended_by(offset + 5), 3);
        assert_eq!(hits.starting_at_or_after(offset + 4), 2);
        assert_eq!(hits.get(1599), Some(offset + 3197..offset + 3200));
        assert_eq!(hits.ended_by(s.len()), hits.len());
    }

    fn compare(text: &str, query: &str, case: bool, whole: bool, dense: bool) {
        let mut expected = Vec::new();
        Matcher::new(query, case, whole).visit(text, |hit| {
            expected.push(hit);
            true
        });
        let hits = Matches::search(text, 0..text.len(), query, case, whole);
        assert_eq!(!hits.starts.blocks.is_empty(), dense);
        assert_eq!(hits.len(), expected.len());
        assert!(hits.iter_from(0).eq(expected.iter().cloned()));
        for offset in 0..=text.len() + 2 {
            assert_eq!(
                hits.ended_by(offset),
                expected.partition_point(|r| r.end <= offset)
            );
            assert_eq!(
                hits.starting_at_or_after(offset),
                expected.partition_point(|r| r.start < offset)
            );
        }
        for (i, hit) in expected.into_iter().enumerate() {
            assert_eq!(hits.get(i), Some(hit));
        }
        assert_eq!(hits.get(hits.len()), None);
        assert_eq!(hits.get(usize::MAX), None);
        assert_eq!(hits.ended_by(usize::MAX), hits.len());
        assert_eq!(hits.starting_at_or_after(usize::MAX), hits.len());
    }

    #[test]
    fn matches_vector_navigation_in_sparse_and_dense_documents() {
        compare("", "", false, true, false);
        compare("K K k_-K", "k", false, true, false);
        compare(&"a".repeat(256), "A", false, false, false);
        compare(&"a".repeat(257), "A", false, false, true);
        compare(&"猫a猫".repeat(1024), "猫", true, false, true);
        compare(&"İ i\u{307} i İ".repeat(512), "İ", false, true, true);
        let text = format!(
            "{}{}{}{}",
            "x".repeat(511),
            "kKK".repeat(512),
            "x".repeat(3300),
            "K".repeat(1200)
        );
        compare(&text, "k", false, false, true);
        compare(&text, "missing", false, false, false);
    }

    #[test]
    fn a_million_single_byte_hits_need_two_bitmaps() {
        let text = "x".repeat(1_048_576);
        let hits = Matches::search(&text, 0..text.len(), "x", false, false);
        assert_eq!(hits.len(), text.len());
        assert_eq!(hits.sparse.capacity(), 0);
        assert_eq!(hits.get(1_048_575), Some(1_048_575..1_048_576));
        assert_eq!(hits.iter_from(1_048_560).count(), 16);
        let bytes = (hits.starts.blocks.len() + hits.last_bytes.blocks.len()) * size_of::<Block>();
        assert!(bytes < 300 * 1024);
    }
}
