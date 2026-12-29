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
    let widget = r
        .widget(label)
        .unwrap_or_else(|| panic!("{label} missing in {:?}", r.labels()));
    r.click(widget.center());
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
