use super::*;
use crate::app::tests::test_app;
use std::fs;
use weave_text_editor::edit::{Edit, Selection};

#[test]
fn compare_menu_pairs_the_active_tab_with_the_requested_text_only() {
    let mut host = Host::default();
    let text = host.new_document(DocumentKind::PlainText).unwrap();
    let sheet = host.new_document(DocumentKind::Spreadsheet).unwrap();
    assert_eq!(pair_for(&host.workspace, text), None);
    let rich = host.new_document(DocumentKind::RichText).unwrap();
    assert_eq!(pair_for(&host.workspace, sheet), None);
    assert_eq!(pair_for(&host.workspace, text), Some([rich, text]));
    assert_eq!(pair_for(&host.workspace, rich), Some([rich, text]));
    let md = host.new_document(DocumentKind::Markdown).unwrap();
    assert_eq!(pair_for(&host.workspace, md), None);
    assert_eq!(pair_for(&host.workspace, text), Some([md, text]));
    assert_eq!(pair_for(&host.workspace, rich), Some([md, rich]));
    assert!(OpenComparison::load(&host, [rich, text]).is_none());
    assert!(OpenComparison::load(&host, [md, md]).is_none());
    assert!(OpenComparison::load(&host, [md, sheet]).is_none());
}

fn conflict(
    folder: &Path,
    initial: &str,
    local: &str,
    external: &[u8],
) -> (WeaveApp, TabId, PathBuf) {
    let path = folder.join("资料.md");
    fs::write(&path, initial).unwrap();
    let mut host = Host::default();
    let id = host.open(&path).unwrap();
    let Editor::TextFile(editor) = &mut host.active_mut().unwrap().editor else {
        panic!("text document")
    };
    editor.apply(Edit {
        range: 0..initial.len(),
        text: local.to_owned(),
        selection: Selection::caret(local.len()),
    });
    fs::write(&path, external).unwrap();
    let mut app = test_app(host);
    assert!(!app.save(id, false).unwrap());
    (app, id, path)
}

fn preview(app: &WeaveApp) -> Preview {
    let conflict = app.save_conflict.as_ref().unwrap();
    assert!(Preview::supported(&app.host, conflict));
    Preview::load(&app.host, conflict)
}

#[test]
fn verified_disk_and_local_versions_are_compared_as_source_across_encodings() {
    let dir = tempfile::tempdir().unwrap();
    let external: Vec<u8> = "\u{feff}预算\r\n总价 45 元\r\n保留\r\n说明\t外部"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let (app, id, path) = conflict(
        dir.path(),
        "original",
        "预算\n总价 15 元\n保留\n说明\t本地",
        &external,
    );
    let comparison = preview(&app).0.unwrap();
    assert_eq!(encoding(comparison.docs[0].format), "UTF-8");
    assert_eq!(encoding(comparison.docs[1].format), "UTF-16 LE BOM");
    assert_eq!(comparison.groups.len(), 2);
    assert_eq!(comparison.row(&comparison.groups[0], 0, 0).number, 2);
    assert_eq!(
        comparison.row(&comparison.groups[0], 0, 0).label,
        "总价 15 元↵"
    );
    assert_eq!(
        comparison.row(&comparison.groups[0], 1, 0).label,
        "总价 45 元↵"
    );
    assert_eq!(comparison.row(&comparison.groups[1], 1, 0).number, 4);
    assert_eq!(
        comparison.row(&comparison.groups[1], 1, 0).label,
        "说明⇥外部"
    );
    assert!(app.host.dirty(id));
    assert_eq!(fs::read(path).unwrap(), external);
}

#[test]
fn big_comparison_lays_out_only_visible_rows_in_a_short_window() {
    let dir = tempfile::tempdir().unwrap();
    let local = "甲\n".repeat(MAX_LINES);
    let disk = "乙\n".repeat(MAX_LINES);
    let (app, id, path) = conflict(dir.path(), "original", &local, disk.as_bytes());
    let mut view = preview(&app);
    let groups = &view.0.as_ref().unwrap().groups;
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].lines[1].len(), MAX_LINES);
    assert!(
        view.0
            .as_ref()
            .unwrap()
            .docs
            .iter()
            .all(|d| d.prepared() == 0)
    );
    let ctx = egui::Context::default();
    for _ in 0..3 {
        let raw = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(610.0, 376.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |_| {
            assert!(!view.show(&ctx, &path));
        });
        out.textures_delta.clear();
        assert!(
            out.shapes.len() < 600,
            "{} shapes for {} visible points",
            out.shapes.len(),
            376
        );
    }
    assert!(app.host.dirty(id));
    assert_eq!(fs::read(path).unwrap(), disk.as_bytes());
}

#[test]
fn only_long_pairs_are_prepared_and_clipping_preserves_the_complete_source() {
    let prefix = "甲🐱".repeat(1024);
    let a = format!("开头\n{prefix}尾\n短\n");
    let b = format!("开头\n{prefix}末\n小\n");
    let comparison = Comparison::between((&a, Format::default()), (&b, Format::default())).unwrap();
    let group = &comparison.groups[0];
    assert!(group.shortened);
    for (side, last, row, original) in [(0, "尾", "短↵", a), (1, "末", "小↵", b)] {
        let doc = &comparison.docs[side];
        assert_eq!(doc.prepared(), 1);
        let long = comparison.row(group, side, 0);
        assert!(long.label.starts_with('…'));
        assert_eq!(&long.label[long.changed], last);
        assert_eq!(comparison.row(group, side, 1).label, row);
        assert_eq!(
            &doc.text[doc.bytes(&group.lines[side])],
            original.trim_start_matches("开头\n")
        );
    }
}

#[test]
fn refuses_a_new_revision_or_oversized_input_without_dropping_the_edit() {
    let dir = tempfile::tempdir().unwrap();
    let (app, id, path) = conflict(dir.path(), "A", "draft", b"B");
    fs::write(path, "C").unwrap();
    assert_eq!(preview(&app).0.err(), Some(CHANGED));
    assert!(app.host.dirty(id));
    for too_big in [vec![b'x'; MAX_BYTES + 1], vec![b'\n'; MAX_LINES + 1]] {
        let (app, id, _) = conflict(dir.path(), "x", "draft", &too_big);
        assert_eq!(preview(&app).0.err(), Some(TOO_LARGE));
        assert!(app.host.dirty(id));
    }
    let (app, _, _) = conflict(dir.path(), "x", "draft", b"\0\0\0\0");
    assert_eq!(preview(&app).0.err(), Some(INVALID));
}

#[test]
fn long_multibyte_lines_keep_the_first_changed_character_and_bound_layout() {
    let prefix = "✉️已确认".repeat(100_000);
    let left = format!("{prefix}左{prefix}");
    let right = format!("{prefix}右{prefix}");
    let (text, changed, shortened) = excerpt(&left, &right);
    assert!(shortened);
    assert_eq!(&text[changed], "左");
    assert!(text.starts_with('…') && text.contains('左') && text.ends_with('…'));
    assert!(text.chars().count() <= MAX_CHARS + 2);
}

#[test]
fn highlights_only_the_changed_range_even_across_marker_and_unicode_boundaries() {
    for (a, b, expected) in [
        ("总额 115.00 元\n", "总额 135.00 元\n", "1"),
        ("备注\t😀回执\n", "备注\t🎉回执\n", "😀"),
        ("a\n", "a", "↵"),
        ("ab", "abc", ""),
        ("aa", "a", "a"),
        ("\tA", "\tA", ""),
        ("", "AB", ""),
        ("ABC", "none", "ABC"),
    ] {
        let (label, changed, short) = excerpt(a, b);
        assert_eq!(&label[changed], expected);
        assert!(!short);
    }
}

#[test]
fn escape_from_the_viewer_returns_to_the_question_even_when_closing() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, id, path) = conflict(dir.path(), "old", "current", b"someone else");
    app.begin_close(Some(id), false);
    let ctx = egui::Context::default();
    app.advance_close(&ctx);
    assert_eq!(app.close_prompt, Some(id));
    assert!(!app.save(id, false).unwrap());
    app.conflict_preview = Some(DiskPreview::load(
        &app.host,
        app.save_conflict.as_ref().unwrap(),
    ));
    let frame = |app: &mut WeaveApp, key: Option<Key>| {
        let raw = egui::RawInput {
            events: key
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect(),
            ..Default::default()
        };
        ctx.run_ui(raw, |_| app.dialogs(&ctx))
            .textures_delta
            .clear();
    };
    frame(&mut app, None);
    frame(&mut app, Some(Key::Escape));
    assert!(app.conflict_preview.is_none());
    assert_eq!(app.save_conflict.as_ref().unwrap().tab, id);
    assert_eq!(app.close_prompt, Some(id));
    assert!(app.close_plan.is_some());
    assert!(app.host.dirty(id));
    assert_eq!(fs::read(path).unwrap(), b"someone else");
}

#[test]
fn html_preview_uses_markup_and_recognizes_equivalent_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.html");
    fs::write(&path, "<p>A</p>\n").unwrap();
    let mut host = Host::default();
    let id = host.open(&path).unwrap();
    let Editor::Rich(editor) = &mut host.active_mut().unwrap().editor else {
        panic!("HTML")
    };
    editor.apply(Edit {
        range: 3..4,
        text: "B".into(),
        selection: Selection::caret(4),
    });
    fs::write(&path, "<p>B</p>\r\n").unwrap();
    let mut app = test_app(host);
    assert!(!app.save(id, false).unwrap());
    assert!(preview(&app).0.unwrap().groups.is_empty());
    assert!(app.host.dirty(id));
}
