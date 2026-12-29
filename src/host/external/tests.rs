use super::*;
use crate::host::{SaveOutcome, extension};
use std::fs;
use weave_text_editor::edit::{Edit, Selection};

fn open(dir: &Path) -> (Host, TabId, PathBuf) {
    let path = dir.canonicalize().unwrap().join("原件.txt");
    fs::write(&path, "first").unwrap();
    let mut host = Host::default();
    let id = host.open(&path).unwrap();
    (host, id, path)
}

fn check(host: &mut Host, id: TabId) -> Option<SaveConflict> {
    let doc = host.documents.get_mut(&id).unwrap();
    if let Some(update) = doc.disk_check().unwrap().read().unwrap() {
        doc.observe(update);
    }
    doc.review(id)
}

fn text(host: &Host, id: TabId) -> &str {
    let Editor::TextFile(app) = &host.documents[&id].editor else {
        panic!()
    };
    app.text()
}

#[test]
fn cached_stamps_skip_reads_and_replacement_preserving_size_and_mtime_is_detected() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, id, path) = open(dir.path());
    let unchanged = |h: &Host| {
        h.documents[&id]
            .disk_check()
            .unwrap()
            .read()
            .unwrap()
            .is_none()
    };
    assert!(unchanged(&h));
    let time = fs::metadata(&path).unwrap().modified().unwrap();
    let replace = |bytes: &str| {
        let next = path.with_extension("new");
        fs::write(&next, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&next)
            .unwrap()
            .set_modified(time)
            .unwrap();
        fs::rename(next, &path).unwrap();
    };
    replace("first");
    assert!(!unchanged(&h));
    assert!(check(&mut h, id).is_none());
    assert!(unchanged(&h));
    replace("other");
    let change = check(&mut h, id).unwrap();
    assert_eq!(
        change.change,
        DiskChange::Modified(DiskVersion::read(&path).unwrap())
    );
    assert!(unchanged(&h));
    h.active_mut().unwrap().dismiss_change();
    replace("other");
    assert!(check(&mut h, id).is_none());
    assert!(
        matches!(h.checked_save(id, &path, None).unwrap(), SaveOutcome::Conflict(c) if c == change)
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "other");
    replace("third");
    assert_ne!(check(&mut h, id).unwrap(), change);
    replace("first");
    assert!(check(&mut h, id).is_none());
    replace("other");
    assert_eq!(check(&mut h, id), Some(change));
    assert_eq!(text(&h, id), "first");
}

#[test]
fn old_worker_answers_do_not_survive_same_content_saves_or_save_as() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, id, path) = open(dir.path());
    for dest in [path.clone(), path.with_file_name("副本.txt")] {
        fs::write(&path, "external").unwrap();
        let stale = h
            .active()
            .unwrap()
            .disk_check()
            .unwrap()
            .read()
            .unwrap()
            .unwrap();
        fs::write(&path, "first").unwrap();
        h.save_as(id, &dest).unwrap();
        h.active_mut().unwrap().observe(stale);
        assert!(h.active().unwrap().external_change().is_none());
        assert_eq!(h.path(id), Some(dest.as_path()));
        assert!(check(&mut h, id).is_none());
        assert_eq!(fs::read_to_string(dest).unwrap(), "first");
    }
}

#[test]
fn disappearance_then_restoration_never_opens_or_writes_to_a_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, id, path) = open(dir.path());
    let moved = path.with_file_name("moved");
    fs::rename(&path, &moved).unwrap();
    let review = check(&mut h, id).unwrap();
    assert_eq!(review.change, DiskChange::Missing);
    assert!(!h.can_reload(id));
    assert!(h.reload(&egui::Context::default(), &review).is_err());
    h.active_mut().unwrap().dismiss_change();
    assert!(check(&mut h, id).is_none());
    fs::create_dir(&path).unwrap();
    assert_eq!(check(&mut h, id).unwrap().change, DiskChange::Redirected);
    fs::remove_dir(&path).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&moved, &path).unwrap();
        assert_eq!(check(&mut h, id).unwrap().change, DiskChange::Redirected);
        fs::remove_file(&path).unwrap();
    }
    fs::rename(moved, &path).unwrap();
    assert!(check(&mut h, id).is_none());
    assert_eq!(fs::read_to_string(path).unwrap(), "first");
}

#[test]
fn reload_requires_the_same_clean_tab_and_disk_revision() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, id, path) = open(dir.path());
    let ctx = egui::Context::default();
    fs::write(&path, "second").unwrap();
    let review = check(&mut h, id).unwrap();
    assert!(h.can_reload(id));
    let neighbor = h.new_document(DocumentKind::PlainText).unwrap();
    assert!(h.documents[&neighbor].disk_check().is_none());
    assert!(h.reload(&ctx, &review).is_err());
    h.workspace.activate(id);
    fs::write(&path, "third").unwrap();
    assert!(h.reload(&ctx, &review).is_err());
    assert_eq!(text(&h, id), "first");
    let latest = check(&mut h, id).unwrap();
    assert!(h.reload(&ctx, &review).is_err());
    h.reload(&ctx, &latest).unwrap();
    assert_eq!(h.workspace.active(), Some(id));
    assert_eq!(h.workspace.tabs().len(), 2);
    assert_eq!(text(&h, id), "third");
    assert!(!h.dirty(id));
    assert!(check(&mut h, id).is_none());
    assert!(h.reload(&ctx, &latest).is_err());
    assert!((h.export_writer())(&path, b"cannot overwrite").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "third");
    assert!(matches!(
        h.checked_save(id, &path, None).unwrap(),
        SaveOutcome::Saved
    ));
}

#[test]
fn a_late_edit_or_an_unreadable_replacement_keeps_the_old_editor_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, id, path) = open(dir.path());
    let ctx = egui::Context::default();
    fs::write(&path, [0, 1, 0, 2, 0, 3, 0]).unwrap();
    let bad = check(&mut h, id).unwrap();
    assert!(h.reload(&ctx, &bad).is_err());
    assert_eq!(text(&h, id), "first");
    fs::write(&path, "valid").unwrap();
    let review = check(&mut h, id).unwrap();
    let Editor::TextFile(editor) = &mut h.active_mut().unwrap().editor else {
        panic!()
    };
    editor.apply(Edit {
        range: 0..0,
        text: "稿".into(),
        selection: Selection::caret(1),
    });
    assert!(h.reload(&ctx, &review).is_err());
    assert!(h.dirty(id));
    assert_eq!(text(&h, id), "稿first");
    assert!(h.active().unwrap().editor.history_available().0);
    assert_eq!(fs::read_to_string(path).unwrap(), "valid");
}

#[test]
fn all_seven_document_kinds_can_reload_an_external_save_in_place() {
    let dir = tempfile::tempdir().unwrap();
    for kind in [
        DocumentKind::Text,
        DocumentKind::Spreadsheet,
        DocumentKind::Presentation,
        DocumentKind::Pdf,
        DocumentKind::PlainText,
        DocumentKind::Markdown,
        DocumentKind::RichText,
    ] {
        let path = dir
            .path()
            .canonicalize()
            .unwrap()
            .join(format!("a.{}", extension(kind)));
        let mut writer = Host::default();
        let w = writer.new_document(kind).unwrap();
        writer.save_as(w, &path).unwrap();
        let mut reader = Host::default();
        let id = reader.open(&path).unwrap();
        let editor = &mut writer.active_mut().unwrap().editor;
        let edit = || Edit {
            range: 0..0,
            text: "insert".into(),
            selection: Selection::caret(6),
        };
        match editor {
            Editor::TextFile(a) => a.apply(edit()),
            Editor::Rich(a) => a.apply(edit()),
            other => {
                let (op, params) = match kind {
                    DocumentKind::Text => ("text.insert", serde_json::json!({"text":"other"})),
                    DocumentKind::Spreadsheet => {
                        ("cell.set", serde_json::json!({"cell":"A1","input":"new"}))
                    }
                    DocumentKind::Presentation => ("slide.new", serde_json::json!({"title":"new"})),
                    DocumentKind::Pdf => ("page.rotate", serde_json::json!({})),
                    _ => unreachable!(),
                };
                other.command(op, params).unwrap();
            }
        }
        writer.save_as(w, &path).unwrap();
        let before = DiskVersion::read(&path).unwrap();
        let review = check(&mut reader, id).unwrap();
        reader
            .reload(&egui::Context::default(), &review)
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        assert_eq!(reader.documents[&id].disk.as_ref(), Some(&before));
        assert_eq!(reader.path(id), Some(path.as_path()));
        assert_eq!(reader.workspace.active(), Some(id));
        assert_eq!(reader.workspace.tab(id).unwrap().kind, kind);
        assert!(reader.documents[&id].external_change().is_none());
        assert!(!reader.dirty(id), "{kind:?}");
        assert_eq!(DiskVersion::read(&path).unwrap(), before);
    }
}
