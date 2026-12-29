//! Drive the same input, worker, focus restoration and modal paths as a
//! running window. The first check after Save uses no wall-clock delay.
use super::*;
use crate::editor::Editor;
use std::fs;

fn setup(path: &Path) -> (Running, TabId) {
    let (mut r, id) = Running::new(DocumentKind::PlainText);
    r.type_text("原稿");
    assert!(r.app.save_to(id, path, None).unwrap());
    fs::write(path, "其他程序的版本").unwrap();
    wait_for_label(&mut r, "忽略本次");
    r.idle(3);
    assert!(
        r.output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(
                |(_, node)| node.value().is_some_and(|s| s.contains("文件已在外部修改"))
                    && node.live() == Some(egui::accesskit::Live::Polite)
            )
    );
    assert!(r.can_sleep());
    assert!(!r.app.blocking_dialog_open());
    assert_eq!(text(&r, id), "原稿");
    (r, id)
}

fn has_message(r: &Running, part: &str) -> bool {
    r.output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, node)| node.value().is_some_and(|s| s.contains(part)))
}

fn text(r: &Running, id: TabId) -> &str {
    let Editor::TextFile(editor) = &r.app.host.documents[&id].editor else {
        panic!()
    };
    editor.text()
}

fn click(r: &mut Running, label: &str) {
    // A disabled banner can contain the same action as the current modal.
    let bounds = r
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| !n.is_disabled() && n.label() == Some(label))
        .and_then(|(_, n)| n.bounds())
        .unwrap_or_else(|| panic!("{label} missing in {:?}", r.labels()));
    r.click(egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.0,
        (bounds.y0 + bounds.y1) as f32 / 2.0,
    ));
    r.idle(3);
}

#[test]
fn reading_and_dismissing_never_consumes_input_or_authorizes_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("外部.txt");
    let (mut r, id) = setup(&path);
    assert!(r.widget("重新加载…").is_some());
    r.type_text("一");
    assert_eq!(text(&r, id), "原稿一");
    assert!(r.widget("重新加载…").is_none());
    click(&mut r, "对比文本");
    assert!(has_message(&r, "磁盘上的内容"));
    assert!(r.widget("采用右侧改动…").is_none());
    assert!(r.app.save_conflict.is_none());
    assert!(r.app.external.reviewing());
    r.type_text("不应进入");
    press(&mut r, Key::Escape);
    assert!(!r.app.host_dialog_open());
    r.type_text("二");
    assert_eq!(text(&r, id), "原稿一二");
    click(&mut r, "忽略本次");
    assert!(r.widget("忽略本次").is_none());
    r.type_text("三");
    assert_eq!(text(&r, id), "原稿一二三");
    assert!(!r.app.save(id, false).unwrap());
    assert!(r.app.save_conflict.is_some());
    assert_eq!(fs::read_to_string(&path).unwrap(), "其他程序的版本");
}

#[test]
fn reload_defaults_to_cancel_then_replaces_only_the_confirmed_tab_and_its_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("原文.txt");
    let (mut r, id) = setup(&path);
    assert!(r.editor(id).history_available().0);
    click(&mut r, "重新加载…");
    assert!(has_message(&r, "重新加载磁盘版本？"));
    press(&mut r, Key::Enter);
    assert!(!r.app.host_dialog_open());
    assert_eq!(text(&r, id), "原稿");
    assert!(r.editor(id).history_available().0);
    click(&mut r, "重新加载…");
    click(&mut r, "重新加载");
    assert!(!r.app.host_dialog_open());
    assert_eq!(r.app.mounted, Some(id));
    assert_eq!(r.app.panes.focused_tab(), Some(id));
    assert_eq!(text(&r, id), "其他程序的版本");
    assert!(!r.app.host.dirty(id));
    assert_eq!(r.editor(id).history_available(), (false, false));
    assert!(r.widget("重新加载…").is_none());
    r.type_text("继续");
    assert_eq!(text(&r, id), "继续其他程序的版本");
    assert!(r.app.save(id, false).unwrap());
    assert_eq!(fs::read_to_string(path).unwrap(), "继续其他程序的版本");
}

#[test]
fn an_external_write_during_reload_confirmation_keeps_both_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("冲突.txt");
    let (mut r, id) = setup(&path);
    click(&mut r, "重新加载…");
    fs::write(&path, "又一份外部版本").unwrap();
    click(&mut r, "重新加载");
    assert!(r.app.error.is_some());
    assert!(!r.app.external.reviewing());
    assert_eq!(text(&r, id), "原稿");
    assert_eq!(fs::read_to_string(path).unwrap(), "又一份外部版本");
    press(&mut r, Key::Escape);
    r.type_text("保留");
    assert_eq!(text(&r, id), "原稿保留");
}

fn wait_for_cell(r: &mut Running, address: &str, value: &str) {
    let start = std::time::Instant::now();
    while !r
        .output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, node)| {
            node.value()
                .is_some_and(|s| s.contains(address) && s.ends_with(value))
                && node.role() == egui::Role::Label
        })
    {
        r.idle(1);
        assert!(
            start.elapsed().as_secs() < 5,
            "missing {address} in {:?}",
            r.labels()
        );
        std::thread::yield_now();
    }
    r.idle(3);
}

#[test]
fn spreadsheet_differences_are_read_only_in_both_the_notice_and_a_save_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("采购表.xlsx");
    let (mut r, id) = Running::new(DocumentKind::Spreadsheet);
    let set = |h: &mut Host, cell: &str, value: &str| {
        h.active_mut()
            .unwrap()
            .editor
            .command("cell.set", json!({"cell":cell,"input":value}))
            .unwrap();
    };
    set(&mut r.app.host, "B2", "25");
    set(&mut r.app.host, "Q153", "=2+1");
    assert!(r.app.save_to(id, &path, None).unwrap());
    let mut peer = Host::default();
    let other = peer.open(&path).unwrap();
    set(&mut peer, "B2", "42");
    set(&mut peer, "Q153", "=1+2");
    peer.save_as(other, &path).unwrap();
    let saved = fs::read(&path).unwrap();
    set(&mut r.app.host, "B2", "37");
    r.editor(id)
        .command("selection.set", json!({"cell":"A1"}))
        .unwrap();
    wait_for_label(&mut r, "忽略本次");
    r.idle(4);
    for saving in [false, true] {
        if saving {
            assert!(!r.app.save(id, false).unwrap());
            r.idle(5);
        }
        click(&mut r, "对比文档内容");
        wait_for_cell(&mut r, "B2 · ", " · 37");
        wait_for_cell(&mut r, "B2 · ", " · 42");
        click(&mut r, "仅对比公式");
        wait_for_cell(&mut r, "Q153 · ", " · =2+1");
        wait_for_cell(&mut r, "Q153 · ", " · =1+2");
        press(&mut r, Key::Escape);
        assert_eq!(r.app.save_conflict.is_some(), saving);
        assert!(!r.app.external.reviewing());
        assert!(r.app.conflict_preview.is_none());
        assert_eq!(r.app.host.workspace.active(), Some(id));
        assert_eq!(r.app.host.workspace.tabs().len(), 1);
        assert!(r.app.host.dirty(id));
        assert_eq!(fs::read(&path).unwrap(), saved);
        let Editor::Sheet(app) = r.editor(id) else {
            panic!()
        };
        assert_eq!(app.session.active().unwrap().selection.active.a1(), "A1");
    }
    press(&mut r, Key::Escape);
    assert!(r.app.save_conflict.is_none());
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[test]
fn save_conflict_can_merge_after_dismissal_without_acknowledging_a_save_or_a_close() {
    for action in ["save", "save-all", "quit"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("外部修改.txt");
        let (mut r, id) = setup(&path);
        r.type_text("本地");
        click(&mut r, "忽略本次");
        assert!(r.widget("合并副本…").is_none());
        let mut background = None;
        match action {
            "save" => assert!(!r.app.save(id, false).unwrap()),
            "save-all" => {
                r.app
                    .actions
                    .push_back(Action::New(DocumentKind::PlainText));
                r.idle(8);
                r.type_text("另一份未保存的内容");
                background = r.app.host.workspace.active();
                assert_ne!(background, Some(id));
                r.app.begin_save_all().unwrap();
            }
            _ => {
                r.app.begin_close(None, true);
                r.idle(5);
                assert_eq!(r.app.close_prompt, Some(id));
                press(&mut r, Key::Enter);
            }
        }
        r.idle(6);
        let request = r.app.save_conflict.clone().unwrap();
        assert_eq!(request.tab, id);
        for cancel in [true, false] {
            click(&mut r, "合并副本…");
            wait_for_label(&mut r, "采用磁盘稿");
            r.idle(3);
            assert!(has_message(&r, "创建副本将停止本次保存或关闭操作"));
            assert!(r.app.external.reviewing());
            if cancel {
                press(&mut r, Key::Escape);
                assert!(!r.app.external.reviewing());
                assert_eq!(r.app.save_conflict.as_ref(), Some(&request));
                assert_eq!(r.app.save_all.is_some(), action == "save-all");
                assert_eq!(r.app.close_plan.is_some(), action == "quit");
            } else {
                click(&mut r, "采用磁盘稿");
                click(&mut r, "创建合并副本");
            }
        }
        assert!(!r.app.allow_exit);
        assert!(!r.app.host_dialog_open());
        assert!(r.app.close_prompt.is_none());
        let copy = r.app.mounted.unwrap();
        assert_ne!(copy, id);
        assert_ne!(Some(copy), background);
        assert_eq!(r.app.host.path(copy), None);
        assert!(r.app.host.dirty(copy) && r.app.host.dirty(id));
        assert_eq!(text(&r, id), "原稿本地");
        assert_eq!(text(&r, copy), "其他程序的版本");
        if let Some(tab) = background {
            assert_eq!(text(&r, tab), "另一份未保存的内容");
            assert!(r.app.host.dirty(tab));
            assert_eq!(r.app.host.path(tab), None);
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "其他程序的版本");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn cancelling_a_merge_returns_typing_to_the_original_and_a_stale_merge_never_creates_a_tab() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("合并.txt");
    let (mut r, original) = setup(&path);
    r.type_text("一");
    for cancel in [true, false] {
        click(&mut r, "合并副本…");
        wait_for_label(&mut r, "采用磁盘稿");
        r.idle(3);
        click(&mut r, "采用磁盘稿");
        if cancel {
            press(&mut r, Key::Escape);
            r.type_text("二");
            assert_eq!(text(&r, original), "原稿一二");
        } else {
            fs::write(&path, "另一次外部编辑").unwrap();
            click(&mut r, "创建合并副本");
            assert!(r.app.error.is_some());
            press(&mut r, Key::Escape);
            r.type_text("三");
            assert_eq!(text(&r, original), "原稿一二三");
        }
        assert!(r.app.host.dirty(original));
        assert!(!r.app.external.reviewing());
        assert_eq!(r.app.host.workspace.tabs().len(), 1);
    }
    assert_eq!(fs::read_to_string(path).unwrap(), "另一次外部编辑");
}

#[test]
fn a_merge_requires_all_choices_and_builds_a_separate_unsaved_tab() {
    use weave_text_editor::edit::{Edit, Selection};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("季度.txt");
    let (mut r, original) = Running::new(DocumentKind::PlainText);
    let base = "北京\n币种\n480\n发票\n待复核\n期限\n王";
    let local = "南京\n币种\n500\n发票\n待复核\n期限\n林";
    let disk = "北京\n币种\n530\n发票\n已复核\n期限\n李";
    let set = |r: &mut Running, value: &str| {
        let Editor::TextFile(editor) = r.editor(original) else {
            panic!()
        };
        editor.apply(Edit {
            range: 0..editor.text().len(),
            text: value.to_owned(),
            selection: Selection::caret(0),
        });
    };
    set(&mut r, base);
    assert!(r.app.save_to(original, &path, None).unwrap());
    set(&mut r, local);
    fs::write(&path, disk).unwrap();
    wait_for_label(&mut r, "合并副本…");
    r.idle(4);
    click(&mut r, "合并副本…");
    wait_for_label(&mut r, "采用磁盘稿");
    r.idle(3);
    assert!(has_message(&r, "冲突已处理 0 / 2"));
    let create_enabled = |r: &Running| {
        r.output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("创建合并副本") && !node.is_disabled())
    };
    assert!(!create_enabled(&r));
    click(&mut r, "采用磁盘稿");
    assert!(has_message(&r, "冲突已处理 1 / 2"));
    assert!(!create_enabled(&r));
    click(&mut r, "下一处冲突");
    click(&mut r, "保留编辑稿");
    assert!(has_message(&r, "冲突已处理 2 / 2"));
    assert!(create_enabled(&r));
    click(&mut r, "创建合并副本");
    let copy = r.app.host.workspace.active().unwrap();
    assert_ne!(copy, original);
    assert_eq!(r.app.mounted, Some(copy));
    assert_eq!(r.app.panes.focused_tab(), Some(copy));
    assert_eq!(r.app.host.path(copy), None);
    assert_eq!(
        r.app.host.workspace.tab(copy).unwrap().title,
        "季度 - 合并.txt"
    );
    assert_eq!(text(&r, copy), "南京\n币种\n530\n发票\n已复核\n期限\n林");
    assert_eq!(text(&r, original), local);
    assert!(r.app.host.dirty(copy) && r.app.host.dirty(original));
    assert_eq!(r.editor(copy).history_available(), (false, false));
    assert!(r.editor(original).history_available().0);
    assert!(r.app.save_to(copy, &path, None).is_err());
    let out = path.with_file_name("已确认.txt");
    assert!(r.app.save_to(copy, &out, None).unwrap());
    assert!(!r.app.host.dirty(copy));
    assert!(r.app.host.dirty(original));
    assert_eq!(fs::read_to_string(&path).unwrap(), disk);
    assert_eq!(
        fs::read_to_string(&out).unwrap().replace("\r\n", "\n"),
        text(&r, copy)
    );
    // Neither tab should inherit a modal layer that eats the next input.
    let saved = text(&r, copy).to_owned();
    r.type_text("副本");
    assert_eq!(text(&r, copy), format!("副本{saved}"));
    r.app.actions.push_back(Action::Activate(original));
    r.idle(8);
    assert_eq!(r.app.mounted, Some(original));
    r.type_text("原文");
    assert_eq!(text(&r, original), format!("原文{local}"));
    assert_eq!(text(&r, copy), format!("副本{saved}"));
}

#[test]
fn merge_shortcuts_do_not_type_digits_into_either_tab_or_confirm_an_unresolved_choice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("复核.txt");
    let (mut r, original) = setup(&path);
    r.type_text("本地");
    click(&mut r, "合并副本…");
    wait_for_label(&mut r, "采用磁盘稿");
    r.idle(3);
    let confirm = |r: &mut Running| {
        for pressed in [true, false] {
            r.pass(vec![egui::Event::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND | egui::Modifiers::CTRL,
            }]);
        }
        r.idle(3);
    };
    confirm(&mut r);
    assert!(r.app.external.reviewing());
    assert_eq!(r.app.host.workspace.tabs().len(), 1);
    r.pass(vec![
        egui::Event::Key {
            key: Key::Num2,
            physical_key: Some(Key::Num2),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Text("2".into()),
    ]);
    r.idle(3);
    assert!(has_message(&r, "冲突已处理 1 / 1"));
    confirm(&mut r);
    assert!(!r.app.external.reviewing());
    let copy = r.app.host.workspace.active().unwrap();
    assert_ne!(copy, original);
    assert!(r.app.host.path(copy).is_none());
    assert_eq!(text(&r, copy), "其他程序的版本");
    assert_eq!(text(&r, original), "原稿本地");
    assert_eq!(fs::read_to_string(path).unwrap(), text(&r, copy));
    r.type_text("追加");
    assert_eq!(text(&r, copy), "追加其他程序的版本");
}
