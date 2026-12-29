use super::*;
use crate::app::tests::test_app;
use std::fs;
use weave_text_editor::edit::{Edit, Selection};

fn edit(host: &mut Host, value: &str) {
    let crate::editor::Editor::TextFile(editor) = &mut host.active_mut().unwrap().editor else {
        panic!("text editor")
    };
    editor.apply(Edit {
        range: 0..editor.text().len(),
        text: value.into(),
        selection: Selection::caret(value.len()),
    });
    host.sync_dirty();
}

fn modified(host: &mut Host, path: &Path, value: &str) -> TabId {
    fs::write(path, "initial").unwrap();
    let id = host.open(path).unwrap();
    edit(host, value);
    id
}

fn drive(app: &mut WeaveApp, ctx: &egui::Context) {
    for _ in 0..=app.host.documents.len() {
        if app.save_all.is_none() || !app.file_dialogs.is_empty() || app.save_conflict.is_some() {
            return;
        }
        ctx.run_ui(Default::default(), |_| app.advance_save_all(ctx))
            .textures_delta
            .clear();
    }
    panic!("Save All stalled");
}

#[test]
fn saves_only_modified_tabs_in_order_without_changing_focus_or_undo() {
    let dir = tempfile::tempdir().unwrap();
    let [a, b, c] = ["one.md", "two.txt", "three.json"].map(|name| dir.path().join(name));
    let mut host = Host::default();
    let first = modified(&mut host, &a, "edited A");
    fs::write(&b, "before").unwrap();
    let middle = host.open(&b).unwrap();
    let last = modified(&mut host, &c, "edited C");
    host.workspace.activate(first);
    // Even an external edit to an unmodified tab must not cause a rewrite or prompt.
    fs::write(&b, "external").unwrap();
    let mut app = test_app(host);
    let ctx = egui::Context::default();
    app.dispatch_requests(&ctx, vec![("file.save_all".into(), json!({}))]);
    app.process_actions(&ctx);
    assert!(app.blocking_dialog_open());
    assert_eq!(app.save_all.as_ref().unwrap().pending, [first, last]);
    drive(&mut app, &ctx);
    assert_eq!(fs::read_to_string(a).unwrap(), "edited A");
    assert_eq!(fs::read_to_string(b).unwrap(), "external");
    assert_eq!(fs::read_to_string(c).unwrap(), "edited C");
    assert!(!app.blocking_dialog_open());
    assert!(app.reveal_tab.is_none());
    assert_eq!(app.host.workspace.active(), Some(first));
    assert!(app.host.active().unwrap().editor.history_available().0);
    assert!(
        [first, middle, last]
            .into_iter()
            .all(|id| !app.host.dirty(id))
    );
    app.begin_save_all().unwrap();
    assert!(app.save_all.is_none());
}

#[test]
fn an_out_of_order_completion_neither_skips_the_front_nor_rewrites_a_clean_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = Host::default();
    let [a, b, c] = ["a.txt", "b.txt", "c.txt"].map(|name| dir.path().join(name));
    let first = modified(&mut host, &a, "first");
    let middle = modified(&mut host, &b, "middle");
    let last = modified(&mut host, &c, "last");
    let mut app = test_app(host);
    app.begin_save_all().unwrap();
    assert!(app.save(middle, false).unwrap());
    assert_eq!(
        app.save_all.as_ref().unwrap().pending,
        [first, middle, last]
    );
    fs::write(&b, "external").unwrap();
    drive(&mut app, &egui::Context::default());
    assert!(!app.blocking_dialog_open());
    assert_eq!(fs::read_to_string(a).unwrap(), "first");
    assert_eq!(fs::read_to_string(b).unwrap(), "external");
    assert_eq!(fs::read_to_string(c).unwrap(), "last");
}

#[test]
fn cancelling_a_picker_stops_the_tail_and_preserves_committed_files() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let c = dir.path().join("c.txt");
    let mut host = Host::default();
    let first = modified(&mut host, &a, "saved A");
    let untitled = host.new_text_file("json").unwrap();
    edit(&mut host, "draft B");
    let last = modified(&mut host, &c, "draft C");
    let mut app = test_app(host);
    let ctx = egui::Context::default();
    app.begin_save_all().unwrap();
    drive(&mut app, &ctx);
    assert!(
        matches!(app.file_dialogs.front().unwrap().purpose,FilePurpose::Save(id) if id==untitled)
    );
    assert_eq!(app.save_all.as_ref().unwrap().pending, [untitled, last]);
    assert_eq!(fs::read_to_string(a).unwrap(), "saved A");
    app.complete_file_dialog(FileDialogResult::Cancelled, &ctx);
    assert!(!app.blocking_dialog_open());
    assert!(!app.host.dirty(first));
    assert!(app.host.dirty(untitled) && app.host.dirty(last));
    assert_eq!(fs::read_to_string(c).unwrap(), "initial");
    assert_eq!(app.host.workspace.active(), Some(last));
    assert_eq!(app.host.documents.len(), 3);
}

#[test]
fn recovering_and_picking_a_path_allows_retry_but_never_overwrites_an_open_tab() {
    let dir = tempfile::tempdir().unwrap();
    let draft = dir.path().join("draft.txt");
    let saved = dir.path().join("new.txt");
    let other = dir.path().join("existing.md");
    fs::write(&draft, "recovered text").unwrap();
    let mut host = Host::default();
    let recovered = host
        .restore(DocumentKind::PlainText, "draft.txt", &draft, None)
        .unwrap();
    let last = modified(&mut host, &other, "edited");
    let mut app = test_app(host);
    let ctx = egui::Context::default();
    app.begin_save_all().unwrap();
    drive(&mut app, &ctx);
    app.complete_file_dialog(FileDialogResult::Selected(vec![other.clone()]), &ctx);
    assert_eq!(app.file_dialogs.len(), 1);
    assert_eq!(app.save_all.as_ref().unwrap().pending, [recovered, last]);
    assert_eq!(fs::read_to_string(&other).unwrap(), "initial");
    app.complete_file_dialog(FileDialogResult::Selected(vec![saved.clone()]), &ctx);
    assert_eq!(app.save_all.as_ref().unwrap().pending, [last]);
    drive(&mut app, &ctx);
    assert!(!app.blocking_dialog_open());
    assert_eq!(fs::read_to_string(saved).unwrap(), "recovered text");
    assert_eq!(fs::read_to_string(draft).unwrap(), "recovered text");
    assert_eq!(fs::read_to_string(other).unwrap(), "edited");
    assert!(!app.host.dirty(recovered));
}

#[test]
fn escape_or_quit_cancels_the_save_sequence_without_stray_writes() {
    for quit in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("later.txt");
        let mut host = Host::default();
        let id = modified(&mut host, &path, "keep");
        let mut app = test_app(host);
        let ctx = egui::Context::default();
        app.begin_save_all().unwrap();
        if quit {
            app.actions.push_back(Action::SaveAll);
            app.begin_close(None, true);
            assert!(app.close_plan.as_ref().unwrap().quit);
            assert!(app.actions.is_empty());
        } else {
            app.save_all.as_mut().unwrap().started -= Duration::from_secs(1);
            let raw = egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                    repeat: false,
                }],
                ..Default::default()
            };
            ctx.run_ui(raw, |_| app.dialogs(&ctx))
                .textures_delta
                .clear();
        }
        assert!(app.save_all.is_none());
        assert!(app.host.dirty(id));
        assert_eq!(fs::read_to_string(path).unwrap(), "initial");
    }
}

#[test]
fn deferred_open_waits_and_newly_dirty_files_do_not_join_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let pending = dir.path().join("pending.txt");
    let later = dir.path().join("later.md");
    let external = dir.path().join("external.txt");
    let mut host = Host::default();
    modified(&mut host, &pending, "committed");
    fs::write(&later, "before").unwrap();
    fs::write(&external, "incoming").unwrap();
    let id = host.open(&later).unwrap();
    let mut app = test_app(host);
    let ctx = egui::Context::default();
    app.begin_save_all().unwrap();
    edit(&mut app.host, "late change");
    app.actions.push_back(Action::OpenExternal(external));
    app.process_actions(&ctx);
    assert_eq!(app.host.workspace.active(), Some(id));
    assert_eq!(app.actions.len(), 1);
    drive(&mut app, &ctx);
    assert!(app.host.dirty(id));
    assert_eq!(fs::read_to_string(&pending).unwrap(), "committed");
    assert_eq!(fs::read_to_string(&later).unwrap(), "before");
    app.process_actions(&ctx);
    assert_ne!(app.host.workspace.active(), Some(id));
    assert!(app.host.dirty(id));
}
