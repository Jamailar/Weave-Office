//! A bounded, read-only comparison of two editor sources. Find a shortest
//! edit script for sparse changes, even in runs of repeated lines. Fall back
//! to unique line anchors for large rewrites.

use std::{collections::HashMap, ops::Range};

/// Per-input bounds for interactive comparisons and the CLI.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_LINES: usize = 100_000;

/// Keep terminators attached so a final newline remains observable.
/// Callers supply text already normalized to LF.
pub fn lines(text: &str) -> Option<Vec<&str>> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let rows: Vec<_> = text.split_inclusive('\n').take(MAX_LINES + 1).collect();
    (rows.len() <= MAX_LINES).then_some(rows)
}

/// Half-open, zero-based line ranges in the two inputs. Empty ranges
/// represent insertions or deletions at the given line boundary.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub local: Range<usize>,
    pub disk: Range<usize>,
}

fn trim(mut a: Range<usize>, mut b: Range<usize>, left: &[&str], right: &[&str]) -> Change {
    while !a.is_empty() && !b.is_empty() && left[a.start] == right[b.start] {
        a.start += 1;
        b.start += 1;
    }
    while !a.is_empty() && !b.is_empty() && left[a.end - 1] == right[b.end - 1] {
        a.end -= 1;
        b.end -= 1;
    }
    Change { local: a, disk: b }
}

// A usable anchor occurs exactly once on both sides. Store only lines of
// the left document, then join each right line once. Repeated right matches
// must clear the first result and never revive it on the third occurrence.
fn unique_matches(left: &[&str], right: &[&str]) -> Vec<Option<usize>> {
    let mut indices = HashMap::with_capacity(left.len().min(4096));
    for (i, &line) in left.iter().enumerate() {
        indices
            .entry(line)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(i));
    }
    let mut positions = vec![None; left.len()];
    for (j, &line) in right.iter().enumerate() {
        if let Some(slot) = indices.get_mut(line)
            && let Some(i) = *slot
            && positions[i].replace(j).is_some()
        {
            positions[i] = None;
            *slot = None;
        }
    }
    positions
}

#[derive(Clone, Copy)]
struct Step {
    x: usize,
    y: usize,
    deleted: bool,
}

// Row d, column k holds the furthest point after k deletions and d-k
// insertions, followed by as many matching lines as possible. The caller
// has already stripped matching prefixes and suffixes.
fn shortest(local: &[&str], disk: &[&str], range: &Change) -> Option<Vec<Change>> {
    const MAX_EDITS: usize = 384;
    let a = &local[range.local.clone()];
    let b = &disk[range.disk.clone()];
    if a.len().abs_diff(b.len()) > MAX_EDITS {
        return None;
    }
    // Bound both the trace size and work spent comparing long lines.
    let mut budget = 32 * 1024 * 1024usize;
    let mut trace = vec![vec![Some(Step {
        x: 0,
        y: 0,
        deleted: false,
    })]];
    for d in 1..=MAX_EDITS.min(a.len() + b.len()) {
        let prev = &trace[d - 1];
        let mut row = Vec::with_capacity(d + 1);
        for k in 0..=d {
            let down = prev.get(k).copied().flatten().filter(|s| s.y < b.len());
            let across = k
                .checked_sub(1)
                .and_then(|j| prev[j])
                .filter(|s| s.x < a.len());
            let (mut x, mut y, deleted) = match (down, across) {
                (Some(i), Some(j)) if i.x > j.x => (i.x, i.y + 1, false),
                (_, Some(j)) => (j.x + 1, j.y, true),
                (Some(i), None) => (i.x, i.y + 1, false),
                (None, None) => {
                    row.push(None);
                    continue;
                }
            };
            while x < a.len() && y < b.len() {
                budget = budget.checked_sub(32 + a[x].len().min(b[y].len()))?;
                if a[x] != b[y] {
                    break;
                }
                x += 1;
                y += 1;
            }
            row.push(Some(Step { x, y, deleted }));
            if x == a.len() && y == b.len() {
                trace.push(row);
                return Some(backtrack(&trace, k, range));
            }
        }
        trace.push(row);
    }
    None
}

fn backtrack(trace: &[Vec<Option<Step>>], mut k: usize, range: &Change) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    for d in (1..trace.len()).rev() {
        let deleted = trace[d][k].unwrap().deleted;
        k -= usize::from(deleted);
        let prev = trace[d - 1][k].unwrap();
        let x = range.local.start + prev.x;
        let y = range.disk.start + prev.y;
        let end_x = x + usize::from(deleted);
        let end_y = y + usize::from(!deleted);
        if let Some(next) = changes.last_mut()
            && next.local.start == end_x
            && next.disk.start == end_y
        {
            next.local.start = x;
            next.disk.start = y;
        } else {
            changes.push(Change {
                local: x..end_x,
                disk: y..end_y,
            });
        }
    }
    changes.reverse();
    changes
}

/// Compare two line sequences in document order. Unreported gaps are equal.
pub fn compare(local: &[&str], disk: &[&str]) -> Vec<Change> {
    let range = trim(0..local.len(), 0..disk.len(), local, disk);
    if range.local.is_empty() && range.disk.is_empty() {
        return Vec::new();
    }
    if range.local.is_empty() || range.disk.is_empty() {
        return vec![range];
    }
    if let Some(changes) = shortest(local, disk, &range) {
        return changes;
    }
    let matched = unique_matches(&local[range.local.clone()], &disk[range.disk.clone()]);
    // Longest increasing subsequence of matching disk positions. Tails
    // stores the best last pair for each length. Reconstruct via links.
    let mut pairs: Vec<(usize, usize, Option<usize>)> = Vec::new();
    let mut tails: Vec<usize> = Vec::new();
    for (i, offset) in range.local.clone().zip(matched) {
        let Some(offset) = offset else { continue };
        let j = range.disk.start + offset;
        let n = tails.partition_point(|&k| pairs[k].1 < j);
        let previous = n.checked_sub(1).map(|k| tails[k]);
        let index = pairs.len();
        pairs.push((i, j, previous));
        if n == tails.len() {
            tails.push(index);
        } else {
            tails[n] = index;
        }
    }
    let mut cursor = tails.last().copied();
    let mut anchors = Vec::with_capacity(tails.len());
    while let Some(k) = cursor {
        let (i, j, previous) = pairs[k];
        anchors.push((i, j));
        cursor = previous;
    }
    let mut changes = Vec::new();
    let (mut x, mut y) = (range.local.start, range.disk.start);
    for (i, j) in anchors
        .into_iter()
        .rev()
        .chain([(range.local.end, range.disk.end)])
    {
        let change = trim(x..i, y..j, local, disk);
        if !change.local.is_empty() || !change.disk.is_empty() {
            changes.push(change);
        }
        (x, y) = (i + 1, j + 1);
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_insertions_removals_edits_and_a_final_newline() {
        let a = ["开头\n", "草稿\n", "保留\n", "old\n", "line\n", "结尾"];
        let b = ["开头\n", "保留\n", "new\n", "line\n", "追加\n", "结尾"];
        assert_eq!(
            compare(&a, &b),
            vec![
                Change {
                    local: 1..2,
                    disk: 1..1
                },
                Change {
                    local: 3..4,
                    disk: 2..3
                },
                Change {
                    local: 5..5,
                    disk: 4..5
                },
            ]
        );
        assert_eq!(
            compare(&["苹果"], &["苹果\n"]),
            vec![Change {
                local: 0..1,
                disk: 0..1
            }]
        );
        assert!(compare(&a, &a).is_empty());
        assert!(compare(&[], &[]).is_empty());
    }

    #[test]
    fn two_edits_in_a_repetitive_document_leave_the_shared_middle_out() {
        let mut a = vec!["---\n"; 100_000];
        a[10] = "one\n";
        a[99_900] = "two\n";
        let mut b = a.clone();
        b[10] = "1\n";
        b[99_900] = "2\n";
        assert_eq!(
            compare(&a, &b),
            vec![
                Change {
                    local: 10..11,
                    disk: 10..11
                },
                Change {
                    local: 99_900..99_901,
                    disk: 99_900..99_901
                }
            ]
        );
    }

    #[test]
    fn anchors_are_unique_on_both_sides_even_if_a_line_occurs_three_times() {
        let a = ["a", "b", "c", "a", "d", "e", "f", "g"];
        let b = ["a", "b", "d", "f", "b", "b", "e", "d", "z"];
        assert_eq!(
            unique_matches(&a, &b),
            [None, None, None, None, None, Some(6), Some(3), None]
        );
        assert_eq!(
            unique_matches(&b, &a),
            [None, None, None, Some(6), None, None, Some(5), None, None]
        );
    }

    #[test]
    fn long_rewrites_fall_back_to_the_shared_anchor() {
        let mut a = vec!["a"; 1000];
        let mut b = vec!["b"; 1000];
        a[200] = "anchor";
        b[500] = "anchor";
        assert_eq!(
            compare(&a, &b),
            vec![
                Change {
                    local: 0..200,
                    disk: 0..500
                },
                Change {
                    local: 201..1000,
                    disk: 501..1000
                }
            ]
        );
    }

    // Independent quadratic insertion/deletion distance for tiny inputs.
    fn distance(a: &[&str], b: &[&str]) -> usize {
        let mut costs = (0..=b.len()).collect::<Vec<_>>();
        for (i, left) in a.iter().enumerate() {
            let mut diagonal = costs[0];
            costs[0] = i + 1;
            for (j, right) in b.iter().enumerate() {
                let next = if left == right {
                    diagonal
                } else {
                    costs[j].min(costs[j + 1]) + 1
                };
                diagonal = std::mem::replace(&mut costs[j + 1], next);
            }
        }
        costs[b.len()]
    }

    #[test]
    fn every_group_can_be_applied_without_losing_any_difference() {
        // Exhaust all short pairs over an alphabet with repeated and empty lines.
        let mut inputs = vec![Vec::new()];
        for n in 1..=4 {
            for mut value in 0..3usize.pow(n) {
                inputs.push(
                    (0..n)
                        .map(|_| {
                            let line = ["\n", "a\n", "文\n"][value % 3];
                            value /= 3;
                            line
                        })
                        .collect(),
                );
            }
        }
        for a in &inputs {
            for b in &inputs {
                let mut old = 0;
                let mut new = 0;
                let mut cost = 0;
                for change in compare(a, b) {
                    assert_eq!(a[old..change.local.start], b[new..change.disk.start]);
                    assert_ne!(a[change.local.clone()], b[change.disk.clone()]);
                    cost += change.local.len() + change.disk.len();
                    old = change.local.end;
                    new = change.disk.end;
                }
                assert_eq!(a[old..], b[new..]);
                assert_eq!(cost, distance(a, b), "{a:?} -> {b:?}");
            }
        }
    }
}
