use super::*;
use std::fs;

fn compare(host: &Host, [a, b]: [TabId; 2]) -> Comparison {
    let doc = |id| source(&host.documents[&id].editor).unwrap();
    Comparison::between(doc(a), doc(b)).unwrap()
}

fn bytes(host: &Host, id: TabId) -> Vec<u8> {
    match &host.documents[&id].editor {
        Editor::TextFile(app) => app.bytes().unwrap(),
        Editor::Rich(app) => app.bytes().unwrap(),
        _ => panic!(),
    }
}

fn utf16le(s: &str) -> Vec<u8> {
    "\u{feff}"
        .encode_utf16()
        .chain(s.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[test]
fn applying_one_group_preserves_the_left_format_and_does_not_save_either_file() {
    let dir = tempfile::tempdir().unwrap();
    for (ext, before, after, group, line, expected) in [
        (
            "txt",
            "头\r\n旧\r\n中\r\n末\r\n",
            "头\n新\n中\nExtra\n末\n",
            1,
            4,
            "头\r\n旧\r\n中\r\nExtra\r\n末\r\n",
        ),
        (
            "md",
            "# 预算\r\n- 旧\r\n结束",
            "# 预算\n结束",
            0,
            2,
            "# 预算\r\n结束",
        ),
        (
            "html",
            "<h1>A</h1>\r\n<p>10</p>",
            "<h1>A</h1>\n<p>🥟</p>",
            0,
            2,
            "<h1>A</h1>\r\n<p>🥟</p>",
        ),
        (
            "rs",
            "fn main() {}",
            "fn main() {}\n",
            0,
            1,
            "fn main() {}\n",
        ),
        (
            "txt",
            "一\r\n二\r三\n四",
            "一\n二\n三\n",
            0,
            4,
            "一\r\n二\r三\n",
        ),
        ("txt", "", "一", 0, 1, "一"),
        ("txt", "一", "", 0, 1, ""),
    ] {
        let left = dir.path().join(format!("原件.{ext}"));
        let right = dir.path().join(format!("改稿.{ext}"));
        let original = utf16le(before);
        fs::write(&left, &original).unwrap();
        fs::write(&right, after).unwrap();
        let mut host = Host::default();
        let b = host.open(&right).unwrap();
        let a = host.open(&left).unwrap();
        let mut view = compare(&host, [a, b]);
        view.index = group;
        assert_eq!(view.apply_right(&mut host, [a, b]), Some(line));
        // An editor that has never seen a newline uses the platform default.
        let expected = if cfg!(windows) && ext == "rs" {
            "fn main() {}\r\n"
        } else {
            expected
        };
        assert_eq!(bytes(&host, a), utf16le(expected), "{ext}");
        assert_eq!(bytes(&host, b), after.as_bytes());
        assert!(host.dirty(a) && !host.dirty(b));
        host.active_mut()
            .unwrap()
            .editor
            .command("edit.undo", json!({}))
            .unwrap();
        assert_eq!(bytes(&host, a), original, "{ext}");
        assert!(!host.dirty(a));
        host.active_mut()
            .unwrap()
            .editor
            .command("edit.redo", json!({}))
            .unwrap();
        assert_eq!(bytes(&host, a), utf16le(expected));
        assert_eq!(fs::read(left).unwrap(), original);
        assert_eq!(fs::read(right).unwrap(), after.as_bytes());
    }
}

#[test]
fn changing_either_side_outside_the_excerpt_invalidates_the_edit() {
    let dir = tempfile::tempdir().unwrap();
    let left = dir.path().join("left.txt");
    let right = dir.path().join("right.txt");
    fs::write(&left, format!("左{}", "🐱".repeat(1024))).unwrap();
    fs::write(&right, format!("右{}", "🐱".repeat(1024))).unwrap();
    let mut host = Host::default();
    let b = host.open(&right).unwrap();
    let a = host.open(&left).unwrap();
    let view = compare(&host, [a, b]);
    assert!(view.groups[0].shortened);
    host.workspace.activate(b);
    assert!(view.apply_right(&mut host, [a, b]).is_none());
    host.workspace.activate(a);
    for id in [a, b] {
        let Editor::TextFile(doc) = &mut host.documents.get_mut(&id).unwrap().editor else {
            panic!()
        };
        let end = doc.text().len();
        doc.apply(Edit {
            range: end..end,
            text: "★".to_owned(),
            selection: Selection::caret(end),
        });
        let before = [bytes(&host, a), bytes(&host, b)];
        assert_eq!(view.apply_right(&mut host, [a, b]), None);
        assert_eq!(before, [bytes(&host, a), bytes(&host, b)]);
        host.documents
            .get_mut(&id)
            .unwrap()
            .editor
            .command("edit.undo", json!({}))
            .unwrap();
    }
    assert_eq!(view.apply_right(&mut host, [a, b]), Some(1));
    assert_eq!(bytes(&host, a), bytes(&host, b));
}
