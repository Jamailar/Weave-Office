//! A bounded, read-only comparison of two editor sources. Use matching unique
//! lines as anchors and trim equal edges between them. A run of repeated
//! lines with no unambiguous match can remain a single change group.

use std::{collections::HashMap, ops::Range};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Change {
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

fn unique_indices<'a>(lines: &'a [&str], range: Range<usize>) -> HashMap<&'a str, Option<usize>> {
    let mut indices = HashMap::new();
    for index in range {
        indices
            .entry(lines[index])
            .and_modify(|slot| *slot = None)
            .or_insert(Some(index));
    }
    indices
}

pub(super) fn compare(local: &[&str], disk: &[&str]) -> Vec<Change> {
    let range = trim(0..local.len(), 0..disk.len(), local, disk);
    if range.local.is_empty() && range.disk.is_empty() {
        return Vec::new();
    }
    if range.local.len() < 2 || range.disk.len() < 2 {
        return vec![range];
    }
    let a = unique_indices(local, range.local.clone());
    let b = unique_indices(disk, range.disk.clone());
    // Longest increasing subsequence of matching disk positions. Tails
    // stores the best last pair for each length. Reconstruct via links.
    let mut pairs: Vec<(usize, usize, Option<usize>)> = Vec::new();
    let mut tails: Vec<usize> = Vec::new();
    for i in range.local.clone() {
        let line = local[i];
        if a[line].is_none() {
            continue;
        }
        let Some(&Some(j)) = b.get(line) else {
            continue;
        };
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
                for change in compare(a, b) {
                    assert_eq!(a[old..change.local.start], b[new..change.disk.start]);
                    assert_ne!(a[change.local.clone()], b[change.disk.clone()]);
                    old = change.local.end;
                    new = change.disk.end;
                }
                assert_eq!(a[old..], b[new..]);
            }
        }
    }
}
