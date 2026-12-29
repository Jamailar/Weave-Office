use super::*;
use serde_json::json;
use weave_text_editor::edit::{Edit, Selection};
use weave_workspace::DocumentKind;

fn draft(host: &mut Host, text: &str) -> TabId {
    let tab = host.new_document(DocumentKind::PlainText).unwrap();
    let Editor::TextFile(editor) = &mut host.active_mut().unwrap().editor else {
        panic!()
    };
    editor.apply(Edit {
        range: 0..0,
        text: text.into(),
        selection: Selection::caret(text.len()),
    });
    host.sync_dirty();
    tab
}

fn start(contents: &mut Contents) {
    contents.reset(true);
    contents.due = Some(Instant::now());
}

fn scan(contents: &mut Contents, host: &Host, query: &str) {
    let ctx = egui::Context::default();
    start(contents);
    let deadline = Instant::now() + Duration::from_secs(5);
    while contents.busy() {
        contents.tick(&ctx, host, query);
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(contents.skipped, 0);
}

#[test]
fn searches_live_unsaved_buffers_active_first_then_in_tab_order_across_batches() {
    let mut host = Host::default();
    let mut order = Vec::new();
    for n in 0..18 {
        order.push(draft(&mut host, &format!("tab {n}\n前缀 Atlas 字段")));
    }
    let mut c = Contents::default();
    scan(&mut c, &host, "atlas");
    order.rotate_right(1);
    assert_eq!(c.rows.iter().map(|r| r.tab).collect::<Vec<_>>(), order);
    assert!(
        c.rows
            .iter()
            .all(|r| r.entry.dirty && r.hit.line == 2 && r.hit.column == 4)
    );
    assert_eq!(host.workspace.active(), Some(order[0]));
    let editor = &mut host.active_mut().unwrap().editor;
    reveal(editor, &c.rows[0].hit).unwrap();
    let Editor::TextFile(doc) = editor else {
        panic!()
    };
    assert_eq!(&doc.text()[doc.selection().range()], "Atlas");
    doc.apply(Edit {
        range: 0..0,
        text: "🔎".into(),
        selection: Selection::caret(0),
    });
    assert!(reveal(editor, &c.rows[0].hit).is_err());
}

#[test]
fn changing_the_query_or_flags_discards_pending_results_and_old_workers() {
    let mut host = Host::default();
    draft(&mut host, "Atlas Atlas_more atlas aTlas\n标记");
    let mut c = Contents::default();
    let ctx = egui::Context::default();
    start(&mut c);
    c.tick(&ctx, &host, "标记");
    let stop = c.worker.as_ref().unwrap().cancelled.clone();
    c.match_case = true;
    c.whole_word = true;
    scan(&mut c, &host, "Atlas");
    assert!(stop.load(Ordering::Relaxed));
    assert_eq!(c.rows.len(), 1);
    assert_eq!(c.rows[0].hit.range, 0..5);
    c.match_case = false;
    scan(&mut c, &host, "Atlas");
    assert_eq!(c.rows.len(), 3);
    c.whole_word = false;
    scan(&mut c, &host, "Atlas");
    assert_eq!(c.rows.len(), 4);
    c.reset(false);
    assert!(!c.busy());
    assert!(c.rows.is_empty());
}

#[test]
fn pressing_enter_during_debounce_submits_only_the_current_query_once() {
    let ctx = egui::Context::default();
    let mut host = Host::default();
    draft(&mut host, "Atlas");
    let mut contents = Contents::default();
    contents.reset(true);
    contents.submit();
    assert!(contents.due.unwrap() <= Instant::now());
    assert!(!contents.take_submit());
    let deadline = Instant::now() + Duration::from_secs(5);
    while contents.busy() {
        contents.tick(&ctx, &host, "Atlas");
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(contents.take_submit());
    assert!(!contents.take_submit());
    contents.reset(true);
    contents.submit();
    scan(&mut contents, &host, "At");
    assert!(!contents.take_submit());
    contents.reset(true);
    contents.submit();
    contents.reset(false);
    assert!(!contents.take_submit());
}

#[test]
fn truncation_requires_an_extra_match_even_when_the_limit_fills_a_previous_batch() {
    for extra in [false, true] {
        let mut host = Host::default();
        for _ in 0..16 {
            draft(&mut host, "no hits here");
        }
        draft(&mut host, if extra { "x" } else { "" });
        let first = draft(&mut host, &"x ".repeat(LIMIT));
        let mut c = Contents::default();
        scan(&mut c, &host, "x");
        assert_eq!(c.rows.len(), LIMIT);
        assert!(c.rows.iter().all(|r| r.tab == first));
        assert_eq!(c.truncated, extra);
        assert!(!c.busy());
    }
}

#[test]
fn searches_unsaved_office_models_and_navigates_without_changing_text() {
    let mut host = Host::default();
    let word = host.new_document(DocumentKind::Text).unwrap();
    host.active_mut()
        .unwrap()
        .editor
        .command("text.insert", json!({"text":"Alpha Atlas"}))
        .unwrap();
    let sheet = host.new_document(DocumentKind::Spreadsheet).unwrap();
    let editor = &mut host.active_mut().unwrap().editor;
    editor
        .command("cell.set", json!({"cell":"Q153","input":"Atlas 资金"}))
        .unwrap();
    editor
        .command("selection.set", json!({"cell":"A1"}))
        .unwrap();
    let slides = host.new_document(DocumentKind::Presentation).unwrap();
    let editor = &mut host.active_mut().unwrap().editor;
    editor
        .command(
            "slide.new",
            json!({"layout":"titleAndContent","title":"Atlas Guide","body":"正文"}),
        )
        .unwrap();
    editor.command("slide.go", json!({"index":0})).unwrap();
    let mut c = Contents::default();
    scan(&mut c, &host, "Atlas");
    assert_eq!(
        c.rows.iter().map(|r| r.tab).collect::<Vec<_>>(),
        [slides, word, sheet]
    );
    for row in &c.rows {
        let editor = &mut host.documents.get_mut(&row.tab).unwrap().editor;
        reveal(editor, &row.hit).unwrap();
        if let Editor::Sheet(app) = editor {
            assert!(app.grid.ensure_visible);
        }
    }
    let before: Vec<_> = c.rows.iter().map(|r| r.hit.clone()).collect();
    scan(&mut c, &host, "Atlas");
    assert_eq!(
        c.rows.iter().map(|r| r.hit.clone()).collect::<Vec<_>>(),
        before
    );
    let editor = &mut host.documents.get_mut(&slides).unwrap().editor;
    let Editor::Slides(app) = editor else {
        panic!()
    };
    let id = app.session.active().unwrap().doc.slides[1].shapes[0].id;
    editor
        .command("text.set", json!({"id":id,"text":"Revised Guide"}))
        .unwrap();
    assert!(reveal(editor, &before[0]).is_err());
}
