use super::*;
use crate::{decode_source, encode_with_lines};

fn plan(a: &str, b: &str, c: &str) -> Plan {
    Plan::new(a.to_string(), b.to_string(), c.to_string()).unwrap()
}

fn resolved(p: &Plan) -> Option<String> {
    p.resolve(None, LineEnding::Lf).map(|(s, _)| s)
}

#[test]
fn independent_edits_keep_insertions_deletions_and_shared_changes_once() {
    let mut p = plan(
        "a\nb\nc\nd\ne\nf\ng\nh\n",
        "A\nb\nc\nd\ne\nF\ng\n",
        "a\nB\nc\nnew\nd\ne\nF\ng\nh\n",
    );
    assert_eq!(p.unresolved(), 0);
    assert!(!p.choose(0, Side::Disk));
    assert_eq!(resolved(&p).unwrap(), "A\nB\nc\nnew\nd\ne\nF\ng\n");
    assert_eq!(p.parts(2), Some(["", "", "new\n"]));
    assert_eq!(p.regions()[3].kind, Kind::Identical);
}

#[test]
fn overlapping_insertions_replacements_and_deletions_need_an_explicit_choice_each() {
    let mut p = plan("前\n中\n后\n尾", "前\n本地\n中\n尾", "前\n磁盘\n中\n改\n尾");
    assert_eq!(p.unresolved(), 2);
    assert!(resolved(&p).is_none());
    assert_eq!(p.parts(1), Some(["后\n", "", "改\n"]));
    assert!(p.choose(1, Side::Disk));
    assert_eq!(p.unresolved(), 1);
    assert!(resolved(&p).is_none());
    assert!(p.choose(0, Side::Local));
    assert_eq!(resolved(&p).unwrap(), "前\n本地\n中\n改\n尾");
    assert!(p.choose(0, Side::Disk));
    assert!(p.choose(1, Side::Local));
    assert_eq!(p.unresolved(), 0);
    assert_eq!(resolved(&p).unwrap(), "前\n磁盘\n中\n尾");
    assert!(!p.choose(usize::MAX, Side::Disk));
}

#[test]
fn no_final_newline_must_not_swallow_an_append() {
    for (a, b) in [("end", "end\nother\n"), ("end\nother\n", "end")] {
        let mut p = plan("end\n", a, b);
        assert_eq!(p.unresolved(), 1);
        assert_eq!(p.parts(0), Some(["end\n", a, b]));
        p.choose(0, Side::Disk);
        assert_eq!(resolved(&p).unwrap(), b);
    }
}

#[test]
fn a_large_change_connecting_several_smaller_ones_is_one_decision() {
    let mut p = plan("a\nb\nc\nd\ne\n", "a\nB\nc\nD\ne\n", "a\nz\ne\n");
    assert_eq!(p.regions().len(), 1);
    assert_eq!(p.parts(0), Some(["b\nc\nd\n", "B\nc\nD\n", "z\n"]));
    assert_eq!(p.unresolved(), 1);
    p.choose(0, Side::Local);
    assert_eq!(resolved(&p).unwrap(), "a\nB\nc\nD\ne\n");
}

#[test]
fn mixed_separators_follow_the_retained_local_lines() {
    let (local, format, mixed) = decode_source("甲\r\n本地\r乙\n丙\r\n丁".as_bytes()).unwrap();
    let p = plan(
        "甲\n本地\n乙\n丙\n丁",
        &local,
        "甲\n本地\n新增\n乙\n三\n四\n丁",
    );
    let (text, lines) = p.resolve(mixed.as_ref(), format.line_ending).unwrap();
    let bytes = encode_with_lines(&text, format, lines.as_ref()).unwrap();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        "甲\r\n本地\r新增\r\n乙\n三\r\n四\r\n丁"
    );
}

#[test]
fn every_short_triple_preserves_common_gaps_and_round_trips_the_chosen_lines() {
    // All terminated/unterminated strings over two possible lines up to length three.
    let mut cases = vec![String::new()];
    for len in 1..=3 {
        for bits in 0..1 << len {
            let mut text = String::new();
            for i in 0..len {
                text.push_str(if bits & (1 << i) == 0 { "a\n" } else { "界\n" });
            }
            cases.push(text.clone());
            text.pop();
            cases.push(text);
        }
    }
    for base in &cases {
        for a in &cases {
            for b in &cases {
                let mut p = plan(base, a, b);
                let separators =
                    MixedLines::from_separators(vec![LineEnding::CrLf; a.matches('\n').count()]);
                let lines = [base, a, b].map(|s| diff::lines(s).unwrap());
                for side in [Side::Local, Side::Disk] {
                    let mut cursor = [0; 3];
                    let mut expected = vec![];
                    for i in 0..p.regions().len() {
                        let r = &p.regions()[i];
                        let ranges = [&r.base, &r.local, &r.disk];
                        let gap = &lines[0][cursor[0]..ranges[0].start];
                        expected.extend_from_slice(gap);
                        for j in 0..3 {
                            assert_eq!(gap, &lines[j][cursor[j]..ranges[j].start]);
                            cursor[j] = ranges[j].end;
                        }
                        let take = match r.kind {
                            Kind::Conflict => side,
                            Kind::Disk => Side::Disk,
                            Kind::Local | Kind::Identical => Side::Local,
                        };
                        let j = if take == Side::Disk { 2 } else { 1 };
                        expected.extend_from_slice(&lines[j][ranges[j].clone()]);
                        if r.kind == Kind::Conflict {
                            assert!(p.choose(i, side));
                        }
                    }
                    let tail = &lines[0][cursor[0]..];
                    assert_eq!(tail, &lines[1][cursor[1]..]);
                    assert_eq!(tail, &lines[2][cursor[2]..]);
                    expected.extend_from_slice(tail);
                    let (merged, endings) = p
                        .resolve(Some(&separators), LineEnding::Lf)
                        .expect("complete choices");
                    assert_eq!(diff::lines(&merged).unwrap(), expected, "{p:?}");
                    assert_eq!(
                        merged.matches('\n').count(),
                        endings.unwrap().separators().len()
                    );
                    if a == b || b == base {
                        assert_eq!(&merged, a)
                    }
                    if a == base {
                        assert_eq!(&merged, b)
                    }
                }
            }
        }
    }
}

#[test]
fn preserve_two_distant_changes_in_repeated_lines_and_bound_each_side() {
    let base = "x\n".repeat(diff::MAX_LINES);
    let mut left = base.clone();
    let mut right = base.clone();
    left.replace_range(1000..1001, "L");
    right.replace_range(180000..180001, "R");
    let p = plan(&base, &left, &right);
    left.replace_range(180000..180001, "R");
    assert_eq!(resolved(&p), Some(left));
    assert!(Plan::new(base + "x", String::new(), String::new()).is_none());
    assert!(
        Plan::new(
            String::new(),
            "a".repeat(diff::MAX_BYTES + 1),
            String::new()
        )
        .is_none()
    );
}
