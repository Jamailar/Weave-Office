use super::*;
use weave_cli::content::Location;

fn workbook(host: &mut Host, cells: &[(&str, &str)]) -> TabId {
    let id = host.new_document(DocumentKind::Spreadsheet).unwrap();
    let editor = &mut host.documents.get_mut(&id).unwrap().editor;
    for (cell, input) in cells {
        editor
            .command("cell.set", json!({"cell":cell,"input":input}))
            .unwrap();
    }
    editor
        .command("selection.set", json!({"cell":"A1"}))
        .unwrap();
    id
}

fn snapshots(host: &Host, ids: [TabId; 2]) -> [Snapshot; 2] {
    ids.map(|id| Snapshot::read(&host.documents[&id].editor).unwrap())
}

#[test]
fn unsaved_cells_show_both_sides_and_navigate_only_to_present_fields() {
    let mut host = Host::default();
    let a = workbook(
        &mut host,
        &[("B2", "12"), ("C3", "Removed"), ("D50", "=1+1")],
    );
    let b = workbook(
        &mut host,
        &[("B2", "15"), ("Q153", "Added"), ("D50", "=2+0")],
    );
    let mut report = compare_models(snapshots(&host, [a, b]), false, &|| false).unwrap();
    assert_eq!(report.counts, [3, 1, 1, 1]);
    assert_eq!(report.rows.len(), 3);
    report.filter(1);
    assert_eq!(report.visible.len(), 1);
    assert_eq!(report.column, 1);
    let row = report.entry(report.visible[0]);
    assert!(row.cells[0].is_none());
    let hit = &row.cells[1].as_ref().unwrap().hit;
    assert_eq!(hit.location.address().0, "/sheet[1]/Q153");
    let editor = &mut host.documents.get_mut(&b).unwrap().editor;
    tab_search::reveal(editor, hit).unwrap();
    let Editor::Sheet(sheet) = editor else {
        panic!()
    };
    assert!(sheet.grid.ensure_visible);
    report.filter(3);
    assert_eq!(report.column, 0);
    assert!(report.entry(report.visible[0]).cells[1].is_none());
    let mut report = compare_models(snapshots(&host, [a, b]), true, &|| false).unwrap();
    assert_eq!(report.counts, [1, 0, 1, 0]);
    let hit = &report.entry(0).cells[1].as_ref().unwrap().hit;
    assert!(matches!(
        &hit.location,
        Location::Cell { formula: true, .. }
    ));
    assert_eq!(hit.preview, "=2+0");
    let editor = &mut host.documents.get_mut(&b).unwrap().editor;
    tab_search::reveal(editor, hit).unwrap();
    editor
        .command("cell.set", json!({"cell":"D50","input":"=0+2"}))
        .unwrap();
    assert!(tab_search::reveal(editor, hit).is_err());
    assert!(host.dirty(a) && host.dirty(b));
}

#[test]
fn filters_include_changes_after_ten_thousand_and_cache_only_a_window() {
    use gridcraft_engine::{
        core::{CellRef, Value},
        model::Workbook,
    };
    let book = |new: bool| {
        let mut wb = Workbook::new();
        let sheet = Arc::make_mut(&mut wb.sheets[0]);
        sheet.name = if new {
            "复核".into()
        } else {
            "初稿".into()
        };
        for i in 0..10_001 {
            sheet.set_value(
                CellRef::new(i, 0),
                Value::Number((i + u32::from(new)) as f64),
            );
        }
        sheet.set_value(
            CellRef::new(10_001, 0),
            Value::Text(format!("{}{new}", "字".repeat(4096)).into()),
        );
        if new {
            sheet.set_value(CellRef::new(10_002, 0), Value::Text("新增".into()));
        }
        Snapshot::Sheet(Arc::new(wb))
    };
    let mut r = compare_models([book(false), book(true)], false, &|| false).unwrap();
    assert_eq!(r.counts, [10003, 1, 10002, 0]);
    assert_eq!(r.permanent, 1);
    assert!(r.cache.contains_key(&10001));
    for i in 0..240 {
        let row = r.entry(i);
        assert_eq!(
            row.cells[1].as_ref().unwrap().hit.preview,
            (i + 1).to_string()
        );
    }
    assert!(r.cache.len() < 140);
    assert!(r.cache.contains_key(&10001));
    r.filter(1);
    assert_eq!(r.visible, [10002]);
    let row = r.entry(r.visible[0]);
    let target = &row.cells[1].as_ref().unwrap().hit;
    assert_eq!(target.location.address().0, "/sheet[1]/A10003");
    assert_eq!(describe_location(&target.location, 1, 1), "A10003 · 复核");
}

#[test]
fn comparing_and_navigating_word_does_not_select_the_whole_paragraph() {
    let mut host = Host::default();
    let mut make = |text: &str| {
        let id = host.new_document(DocumentKind::Text).unwrap();
        host.active_mut()
            .unwrap()
            .editor
            .command("text.insert", json!({"text":text}))
            .unwrap();
        id
    };
    let a = make("签收");
    let b = make("确认");
    let mut report = compare_models(snapshots(&host, [a, b]), false, &|| false).unwrap();
    assert_eq!(report.counts, [1, 0, 1, 0]);
    let hit = &report.entry(0).cells[1].as_ref().unwrap().hit;
    let editor = &mut host.documents.get_mut(&b).unwrap().editor;
    tab_search::reveal(editor, hit).unwrap();
    editor.command("text.insert", json!({"text":"已"})).unwrap();
    let mut newer = compare_models(snapshots(&host, [a, b]), false, &|| false).unwrap();
    assert_eq!(
        newer.entry(0).cells[1].as_ref().unwrap().hit.preview,
        "已确认"
    );
    assert!(tab_search::reveal(&mut host.documents.get_mut(&b).unwrap().editor, hit).is_err());
}

#[test]
fn cancelling_a_comparison_prevents_a_late_reply_from_changing_the_view() {
    let mut host = Host::default();
    let a = workbook(&mut host, &[("B2", "old")]);
    let b = workbook(&mut host, &[("B2", "new")]);
    let side = |id| Side {
        id,
        label: String::new(),
        path: String::new(),
    };
    let sides = [side(a), side(b)];
    let ctx = egui::Context::default();
    let old = Worker::start(&ctx, &host, Sources::Tabs(&sides), false).unwrap();
    let cancelled = old.cancel.clone();
    drop(old);
    assert!(cancelled.load(Ordering::Relaxed));
    assert!(compare_models(snapshots(&host, [a, b]), false, &|| true).is_err());
    let mut view = Viewer::new(DocumentKind::Spreadsheet);
    view.formulas = true;
    let start = std::time::Instant::now();
    loop {
        view.tick(&ctx, &host, Sources::Tabs(&sides));
        if let State::Ready(result) = &view.state {
            assert!(result.rows.is_empty());
            break;
        }
        assert!(!matches!(view.state, State::Failed(_)));
        assert!(start.elapsed().as_secs() < 5);
        std::thread::yield_now();
    }
}

#[test]
fn only_the_reviewed_disk_copy_can_supply_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("比较.xlsx");
    let mut host = Host::default();
    let id = workbook(&mut host, &[("B2", "4"), ("C3", "=1+2")]);
    host.save_as(id, &path).unwrap();
    let version = DiskVersion::read(&path).unwrap();
    let before = disk_fields(&version, false, &|| false).unwrap();
    let editor = &mut host.documents.get_mut(&id).unwrap().editor;
    editor
        .command("cell.set", json!({"cell":"B2","input":"5"}))
        .unwrap();
    host.save_as(id, &path).unwrap();
    assert!(matches!(
        disk_fields(&version, false, &|| false),
        Err(CHANGED)
    ));
    let current = DiskVersion::read(&path).unwrap();
    assert!(disk_fields(&current, true, &|| true).is_err());
    let after = disk_fields(&current, false, &|| false).unwrap();
    let changes = before.compare(after, 100).changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].location().address().0, "/sheet[1]/B2");
    assert_eq!(changes[0].after.as_ref().unwrap().text, "5");
    let redirected = SaveConflict {
        tab: id,
        path: path.with_file_name("another.xlsx"),
        change: DiskChange::Modified(current),
    };
    assert!(matches!(
        Worker::start(
            &egui::Context::default(),
            &host,
            Sources::Disk(&redirected),
            false
        ),
        Err(CHANGED)
    ));
}
