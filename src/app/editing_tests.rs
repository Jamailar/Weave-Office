//! A new document can be edited in the running app: clicks reach the editing surface and the
//! ribbon commands, and typing lands in the document. These drive the whole `eframe::App`
//! (raw input hook, logic and ui, with the host's interface fonts), as the window does.
use super::tests::test_app;
use super::*;

mod external;

const SHEET_BOLD: &str = if cfg!(target_os = "macos") {
    "粗体 (⌘B)"
} else {
    "粗体 (Ctrl+B)"
};

struct Running {
    app: WeaveApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    output: egui::FullOutput,
    time: f64,
}

impl Running {
    fn new(kind: DocumentKind) -> (Self, TabId) {
        Self::after(&[], kind)
    }

    /// Open `before` first, then make `kind` from the running app, as the New button does.
    fn after(before: &[DocumentKind], kind: DocumentKind) -> (Self, TabId) {
        let mut host = Host::default();
        for &earlier in before {
            host.new_document(earlier).expect("earlier document");
        }
        let mut app = test_app(host);
        app.mounted = None;
        app.ui_font = Some(crate::ui_fonts::UiFonts::load());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut running = Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            output: egui::FullOutput::default(),
            time: 0.0,
        };
        for _ in 0..20 {
            running.pass(Vec::new());
        }
        running.app.actions.push_back(Action::New(kind));
        // Fonts, the first layout, thumbnails: settle before the first click.
        for _ in 0..40 {
            running.pass(Vec::new());
        }
        let id = running
            .app
            .host
            .workspace
            .active()
            .expect("the new document is open");
        assert_eq!(running.app.mounted, Some(id));
        (running, id)
    }

    /// One window frame, as eframe runs it.
    fn pass(&mut self, events: Vec<egui::Event>) -> usize {
        self.time += 1.0 / 30.0;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            time: Some(self.time),
            focused: true,
            events,
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut self.app, &self.ctx, &mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(input, |ui| {
            eframe::App::logic(app, ui.ctx(), frame);
            eframe::App::ui(app, ui, frame);
        });
        output.textures_delta.clear();
        let passes = output.platform_output.num_completed_passes;
        self.output = output;
        passes
    }

    /// Settle, then report how many passes the last frames needed.
    fn idle(&mut self, frames: usize) -> usize {
        (0..frames)
            .map(|_| self.pass(Vec::new()))
            .max()
            .unwrap_or(0)
    }

    fn title_changes(&self) -> Vec<&str> {
        self.output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::ViewportCommand::Title(title) => Some(title.as_str()),
                _ => None,
            })
            .collect()
    }

    fn can_sleep(&mut self) -> bool {
        // Allow transient layout and animations. A cursor blink or a recovery timer
        // still lets the event loop sleep between two frames.
        (0..20).any(|_| {
            self.pass(Vec::new());
            !self.output.viewport_output[&egui::ViewportId::ROOT]
                .repaint_delay
                .is_zero()
        })
    }

    fn click(&mut self, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.pass(vec![egui::Event::PointerMoved(pos)]);
        self.pass(vec![button(true)]);
        self.pass(vec![button(false)]);
        self.idle(3);
    }

    fn type_text(&mut self, text: &str) {
        self.pass(vec![egui::Event::Text(text.into())]);
        self.idle(3);
    }

    fn widget(&self, label: &str) -> Option<egui::Rect> {
        let update = self.output.platform_output.accesskit_update.as_ref()?;
        let bounds = update
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))?
            .1
            .bounds()?;
        Some(egui::Rect::from_min_max(
            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
        ))
    }

    fn labels(&self) -> Vec<String> {
        self.output
            .platform_output
            .accesskit_update
            .as_ref()
            .map(|u| {
                u.nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn editor(&mut self, id: TabId) -> &mut crate::editor::Editor {
        &mut self.app.host.documents.get_mut(&id).unwrap().editor
    }
}

#[test]
fn idle_windows_can_sleep_in_every_editor() {
    let mut busy = Vec::new();
    for kind in [
        DocumentKind::Text,
        DocumentKind::Spreadsheet,
        DocumentKind::Presentation,
        DocumentKind::Pdf,
        DocumentKind::PlainText,
        DocumentKind::Markdown,
        DocumentKind::RichText,
    ] {
        let (mut running, _) = Running::new(kind);
        if !running.can_sleep() {
            busy.push((kind, running.ctx.repaint_causes()));
        }
    }
    assert!(busy.is_empty(), "continuous repaint requests: {busy:#?}");
}

#[test]
fn idle_text_carets_stop_scheduling_blinks_and_restart_as_soon_as_typing_resumes() {
    use std::time::{Duration, Instant};

    for kind in [DocumentKind::PlainText, DocumentKind::Markdown] {
        let (mut running, id) = Running::new(kind);
        running.type_text("初稿");
        running.app.last_input = Instant::now() - Duration::from_secs(30);
        running.idle(8);
        let delay = |r: &Running| r.output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert!(
            delay(&running) >= Duration::from_secs(1),
            "{kind:?}: {:?}",
            delay(&running)
        );
        running.type_text("继续");
        running.idle(8);
        assert!(
            delay(&running) < Duration::from_secs(1),
            "{kind:?}: {:?}",
            delay(&running)
        );
        let crate::editor::Editor::TextFile(app) = running.editor(id) else {
            unreachable!()
        };
        assert_eq!(app.text(), "初稿继续");
    }
}

#[test]
fn window_title_changes_only_when_the_visible_title_changes() {
    let (mut running, id) = Running::new(DocumentKind::PlainText);
    let title = running.app.host.workspace.tab(id).unwrap().title.clone();
    assert!(running.title_changes().is_empty());
    running.pass(vec![egui::Event::Text("a".into())]);
    assert_eq!(
        running.title_changes(),
        [format!("{title} • — Weave Office")]
    );
    running.pass(vec![egui::Event::Text("b".into())]);
    assert!(running.title_changes().is_empty());
    running.app.begin_close(Some(id), false);
    assert!(running.can_sleep(), "the save prompt needs no busy loop");
    assert_eq!(running.app.close_prompt, Some(id));
    running.pass(vec![egui::Event::Key {
        key: Key::Escape,
        physical_key: Some(Key::Escape),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    running.idle(4);
    assert!(running.app.close_plan.is_none());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("已保存.txt");
    assert!(running.app.save_to(id, &path, None).unwrap());
    running.pass(Vec::new());
    assert_eq!(running.title_changes(), ["已保存.txt — Weave Office"]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "ab");
    running.app.begin_close(Some(id), false);
    let mut titles = Vec::new();
    for _ in 0..6 {
        running.pass(Vec::new());
        titles.extend(running.title_changes().into_iter().map(str::to_owned));
    }
    assert_eq!(titles, ["Weave Office"]);
    assert!(running.can_sleep());
}

/// Settled frames need one pass: a font set that the host and an editor keep replacing
/// makes every frame a discarded pass, and editors drop input on discarded passes.
#[test]
fn every_new_document_settles_to_single_pass_frames() {
    let kinds = [
        DocumentKind::Text,
        DocumentKind::Spreadsheet,
        DocumentKind::Presentation,
        DocumentKind::Pdf,
    ];
    let mut replayed = Vec::new();
    for before in std::iter::once(None).chain(kinds.map(Some)) {
        for kind in kinds {
            let before: Vec<_> = before.into_iter().collect();
            let (mut running, _) = Running::after(&before, kind);
            let passes = running.idle(10);
            if passes != 1 {
                replayed.push((before, kind, passes));
            }
        }
    }
    assert!(
        replayed.is_empty(),
        "frames keep being replayed: {replayed:?}"
    );
}

#[test]
fn a_new_presentation_takes_a_click_and_typing_in_its_title() {
    let (mut running, id) = Running::new(DocumentKind::Presentation);
    let crate::editor::Editor::Slides(slides) = running.editor(id) else {
        panic!("presentation");
    };
    let slide = slides.slide_rect.expect("the slide was drawn");
    // The title placeholder of the title layout sits in the upper half of the slide.
    let title = egui::pos2(slide.center().x, slide.top() + slide.height() * 0.4);
    running.click(title);
    running.click(title);
    running.type_text("Weave");
    let crate::editor::Editor::Slides(slides) = running.editor(id) else {
        panic!()
    };
    let document = slides.session.active().unwrap();
    let text = serde_json::to_string(&document.doc.slides[0]).unwrap();
    assert!(
        text.contains("Weave"),
        "typing reached the title placeholder; selection {:?}",
        document.selection
    );
}

#[test]
fn a_new_presentations_ribbon_buttons_take_clicks() {
    let (mut running, id) = Running::new(DocumentKind::Presentation);
    let labels = running.labels();
    let button = ["新建 幻灯片", "新建幻灯片", "New Slide"]
        .into_iter()
        .find_map(|label| running.widget(label))
        .unwrap_or_else(|| panic!("no New Slide button among {labels:?}"));
    running.click(button.center());
    let crate::editor::Editor::Slides(slides) = running.editor(id) else {
        panic!()
    };
    assert_eq!(slides.session.active().unwrap().doc.slides.len(), 2);
}

/// As in the window: a presentation made with the New button while a PDF (or a spreadsheet,
/// whose copies of shared faces the host keeps) is open.
#[test]
fn a_presentation_made_next_to_another_document_takes_clicks_and_typing() {
    for before in [DocumentKind::Pdf, DocumentKind::Spreadsheet] {
        let (mut running, id) = Running::after(&[before], DocumentKind::Presentation);
        assert_eq!(running.idle(5), 1, "frames keep being replayed");
        let crate::editor::Editor::Slides(slides) = running.editor(id) else {
            panic!("presentation");
        };
        let slide = slides.slide_rect.expect("the slide was drawn");
        let title = egui::pos2(slide.center().x, slide.top() + slide.height() * 0.4);
        running.click(title);
        running.click(title);
        running.type_text("Weave");
        let crate::editor::Editor::Slides(slides) = running.editor(id) else {
            panic!()
        };
        let document = slides.session.active().unwrap();
        let text = serde_json::to_string(&document.doc.slides[0]).unwrap();
        assert!(
            text.contains("Weave"),
            "{before:?}: selection {:?}",
            document.selection
        );
        let button = running.widget("新建 幻灯片").expect("New Slide button");
        running.click(button.center());
        let crate::editor::Editor::Slides(slides) = running.editor(id) else {
            panic!()
        };
        assert_eq!(slides.session.active().unwrap().doc.slides.len(), 2);
    }
}

/// The ribbon commands under the host's tab row take clicks in every editor, also next to
/// another editor's open document.
#[test]
fn every_editors_ribbon_buttons_take_clicks_next_to_a_presentation() {
    for (kind, label) in [
        (DocumentKind::Text, "居中"),
        (DocumentKind::Spreadsheet, SHEET_BOLD),
    ] {
        let (mut running, id) = Running::after(&[DocumentKind::Presentation], kind);
        assert_eq!(running.editor(id).history_available(), (false, false));
        let button = running
            .widget(label)
            .unwrap_or_else(|| panic!("{kind:?} shows {label}"));
        running.click(button.center());
        assert!(
            running.editor(id).history_available().0,
            "{kind:?}: a click on {label} changed the document"
        );
    }
    let (mut running, id) = Running::after(&[DocumentKind::Presentation], DocumentKind::Pdf);
    let rotate_label = if cfg!(target_os = "macos") {
        "顺时针旋转视图 (⇧⌘+)"
    } else {
        "顺时针旋转视图 (Ctrl+Shift++)"
    };
    let button = running.widget(rotate_label).expect("PDF shows Rotate View");
    running.click(button.center());
    let crate::editor::Editor::Pdf(pdf) = running.editor(id) else {
        panic!("PDF")
    };
    assert_eq!(pdf.views[pdf.active.unwrap()].rotation, 90);
}

/// Typing reaches a new document's editing surface.
#[test]
fn a_new_text_document_and_spreadsheet_take_typing() {
    for kind in [DocumentKind::Text, DocumentKind::Spreadsheet] {
        let (mut running, id) = Running::after(&[DocumentKind::Presentation], kind);
        running.type_text("Weave");
        running.pass(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        running.idle(3);
        assert!(
            running.editor(id).history_available().0,
            "{kind:?}: typing changed the document"
        );
    }
}

/// A busy window can receive an edit and a close request in one pass. The
/// document starts clean so a premature check would discard it silently.
#[test]
fn closing_after_typing_in_one_frame_offers_to_save_the_actual_text() {
    use egui::{Event, Key, Modifiers};
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    for (key, modifiers, quit, edit) in [
        (
            Key::W,
            Modifiers::COMMAND,
            false,
            Event::Text("editor".into()),
        ),
        (
            Key::F4,
            Modifiers::COMMAND,
            false,
            Event::Paste("editor".into()),
        ),
        (
            Key::Q,
            Modifiers::COMMAND,
            true,
            Event::Text("editor".into()),
        ),
        (Key::F4, Modifiers::ALT, true, Event::Paste("editor".into())),
    ] {
        let (mut running, id) = Running::new(DocumentKind::PlainText);
        running.ctx.set_os(egui::os::OperatingSystem::Windows);
        assert!(!running.app.host.dirty(id));
        running.pass(vec![edit, press(key, modifiers)]);
        running.idle(4);
        assert_eq!(running.app.close_prompt, Some(id), "{modifiers:?}+{key:?}");
        assert_eq!(running.app.close_plan.as_ref().map(|p| p.quit), Some(quit));
        assert!(!running.app.allow_exit);
        running.pass(vec![press(Key::Escape, Modifiers::NONE)]);
        running.idle(3);
        assert!(running.app.close_plan.is_none());
        assert!(running.app.host.dirty(id));
        let crate::editor::Editor::TextFile(editor) = running.editor(id) else {
            panic!("expected the original text document");
        };
        assert_eq!(editor.text(), "editor");
    }
}

/// After dismissing a save prompt, the first edit or Undo must work
/// without a click. Input while the prompt is visible stays in the prompt.
#[test]
fn dismissing_a_save_dialog_returns_input_to_the_document() {
    use egui::{Event, Key, Modifiers};
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    for dialog in ["error", "conflict", "close"] {
        let (mut running, id) = Running::new(DocumentKind::PlainText);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("draft.txt");
        if dialog == "conflict" {
            assert!(running.app.save_to(id, &path, None).unwrap());
        }
        running.click(egui::pos2(260., 114.));
        running.type_text("draft");
        let focus = running.ctx.memory(|m| m.focused()).expect("text focus");
        match dialog {
            "error" => running.app.error = Some("Encoding failed".into()),
            "conflict" => {
                std::fs::write(&path, b"external").unwrap();
                assert!(!running.app.save_to(id, &path, None).unwrap());
            }
            _ => {
                running.pass(vec![press(Key::W, Modifiers::COMMAND)]);
            }
        }
        running.idle(4);
        assert!(running.app.blocking_dialog_open(), "{dialog}");
        running.type_text("not part of the document");
        let crate::editor::Editor::TextFile(editor) = running.editor(id) else {
            panic!("expected a text document");
        };
        assert_eq!(editor.text(), "draft", "{dialog}");
        running.pass(vec![press(Key::Escape, Modifiers::NONE)]);
        assert!(!running.app.host_dialog_open(), "{dialog}");
        assert_eq!(running.ctx.memory(|m| m.focused()), Some(focus), "{dialog}");
        running.pass(vec![press(Key::Z, Modifiers::COMMAND)]);
        running.idle(3);
        running.type_text("edited");
        let crate::editor::Editor::TextFile(editor) = running.editor(id) else {
            panic!("expected a text document");
        };
        assert_eq!(editor.text(), "edited", "{dialog}");
        if dialog == "conflict" {
            assert_eq!(std::fs::read(path).unwrap(), b"external");
        }
    }
}

/// Back on a spreadsheet after making a presentation: the sheet's ribbon still takes clicks.
#[test]
fn a_spreadsheets_ribbon_takes_clicks_after_switching_back_from_a_new_presentation() {
    let (mut running, slides) =
        Running::after(&[DocumentKind::Spreadsheet], DocumentKind::Presentation);
    let sheet = *running
        .app
        .host
        .workspace
        .tabs()
        .iter()
        .map(|tab| &tab.id)
        .find(|id| **id != slides)
        .unwrap();
    running.app.actions.push_back(Action::Activate(sheet));
    running.idle(20);
    assert_eq!(running.app.mounted, Some(sheet));
    assert_eq!(running.idle(5), 1, "frames keep being replayed");
    let button = running.widget(SHEET_BOLD).expect("Bold");
    running.click(button.center());
    assert!(running.editor(sheet).history_available().0);
}

fn open_content_search(r: &mut Running) {
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let command = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
    r.pass(vec![key(Key::O, command)]);
    r.idle(3);
    assert!(r.app.tab_search.is_some());
    r.pass(vec![key(Key::Tab, egui::Modifiers::SHIFT)]);
    r.idle(2);
}

/// Exercise the live modal and the following editor frames. A selection
/// applied while egui is still blocking the editor disappears one pass later.
fn choose_match(r: &mut Running, query: &str, snippet: &str) {
    open_content_search(r);
    r.type_text(query);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let rect = loop {
        r.idle(2);
        let label = r.labels().into_iter().find(|s| s.contains(snippet));
        if let Some(label) = label
            && let Some(rect) = r.widget(&label)
        {
            break rect;
        }
        assert!(std::time::Instant::now() < deadline, "{:?}", r.labels());
        std::thread::yield_now();
    };
    r.click(rect.center());
    r.idle(4);
    assert!(r.app.tab_search.is_none());
}

#[test]
fn typing_and_pressing_enter_together_waits_for_the_first_content_match() {
    use crate::editor::Editor;
    let (mut r, id) = Running::new(DocumentKind::PlainText);
    r.type_text("前面 Atlas 后面 Atlas");
    open_content_search(&mut r);
    r.pass(vec![
        egui::Event::Text("atlas".into()),
        egui::Event::Key {
            key: Key::Enter,
            physical_key: Some(Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while r.app.tab_search.is_some() {
        r.idle(1);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    r.idle(5);
    let Editor::TextFile(doc) = r.editor(id) else {
        panic!()
    };
    let start = doc.text().find("Atlas").unwrap();
    assert_eq!(doc.selection().range(), start..start + 5);
}

fn compare_from_tab_menu(r: &mut Running) {
    let pos = egui::pos2(107.0, 21.0);
    r.pass(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        r.pass(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    r.idle(4);
    let button = r
        .widget("与当前标签对比")
        .unwrap_or_else(|| panic!("{:?}", r.labels()));
    r.click(button.center());
    r.idle(4);
    assert!(r.app.open_comparison.is_some());
}

fn press(r: &mut Running, key: Key) {
    for pressed in [true, false] {
        r.pass(vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    r.idle(3);
}

fn wait_for_label(r: &mut Running, part: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !r.labels().iter().any(|s| s.contains(part)) {
        r.idle(1);
        assert!(
            std::time::Instant::now() < deadline,
            "{part} was missing from {:?}",
            r.labels()
        );
        std::thread::yield_now();
    }
}

#[test]
fn blocked_editor_keeps_the_cached_galley_and_rejects_interaction() {
    let ctx = egui::Context::default();
    let mut expected = None;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let text = ui.painter().layout_no_wrap(
            "原稿".into(),
            egui::FontId::proportional(15.0),
            Color32::BLACK,
        );
        expected = Some(text.clone());
        editor_surface(ui, true, |ui| {
            assert!(!ui.is_enabled());
            assert!(!ui.button("修改").enabled());
            ui.painter()
                .galley(egui::pos2(8.0, 80.0), text, Color32::BLACK);
        });
        assert!(ui.is_enabled());
    });
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Text(text) if std::sync::Arc::ptr_eq(
            &text.galley, expected.as_ref().unwrap()
        ))
    }));
}

#[test]
fn using_one_change_can_be_cancelled_then_accepted_and_undone_once() {
    use crate::editor::Editor;
    use weave_text_editor::edit::{Edit, Selection};
    let (mut r, left) = Running::after(&[DocumentKind::PlainText], DocumentKind::PlainText);
    let right = r.app.host.workspace.tabs()[0].id;
    let old = "第一处\n不动\n第二处\n结尾";
    let new = "一\n不动\n二\n补充\n结尾";
    for (id, text) in [(left, old), (right, new)] {
        let Editor::TextFile(doc) = r.editor(id) else {
            panic!()
        };
        doc.apply(Edit {
            range: 0..0,
            text: text.into(),
            selection: Selection::caret(0),
        });
    }
    r.idle(3);
    let click = |r: &mut Running, label: &str| {
        let p = r
            .widget(label)
            .unwrap_or_else(|| panic!("{label} missing from {:?}", r.labels()));
        r.click(p.center());
    };
    let content = |r: &mut Running, id| {
        let Editor::TextFile(doc) = r.editor(id) else {
            panic!()
        };
        doc.text().to_owned()
    };
    compare_from_tab_menu(&mut r);
    press(&mut r, Key::ArrowRight);
    click(&mut r, "采用右侧改动…");
    assert!(r.widget("应用改动").is_some());
    press(&mut r, Key::Escape);
    assert!(r.app.open_comparison.is_some());
    assert!(r.widget("应用改动").is_none());
    assert_eq!(content(&mut r, left), old);
    click(&mut r, "采用右侧改动…");
    click(&mut r, "应用改动");
    r.idle(5);
    assert!(r.app.open_comparison.is_none() && r.app.error.is_none());
    assert_eq!(r.app.mounted, Some(left));
    assert_eq!(content(&mut r, left), "第一处\n不动\n二\n补充\n结尾");
    assert_eq!(content(&mut r, right), new);
    let Editor::TextFile(doc) = r.editor(left) else {
        panic!()
    };
    assert_eq!(
        doc.selection(),
        Selection::caret(old.find("第二处").unwrap())
    );
    r.pass(vec![egui::Event::Key {
        key: Key::Z,
        physical_key: Some(Key::Z),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    r.idle(4);
    assert_eq!(content(&mut r, left), old);
    assert_eq!(content(&mut r, right), new);
}

#[test]
fn source_comparison_scrolls_both_sides_and_jumps_to_a_specific_line() {
    use crate::editor::Editor;
    use weave_text_editor::edit::{Edit, Selection};
    let (mut r, left) = Running::after(&[DocumentKind::PlainText], DocumentKind::PlainText);
    let right = r.app.host.workspace.tabs()[0].id;
    for (id, label, count) in [(left, "初稿", 120), (right, "终稿", 122)] {
        let Editor::TextFile(doc) = r.editor(id) else {
            panic!()
        };
        doc.apply(Edit {
            range: 0..0,
            text: (1..=count).map(|i| format!("{label} {i}\n")).collect(),
            selection: Selection::caret(0),
        });
    }
    r.idle(3);
    compare_from_tab_menu(&mut r);
    let visible = |r: &Running, n: &str| r.labels().iter().filter(|s| s.trim() == n).count();
    assert_eq!(visible(&r, "1"), 2);
    assert_eq!(visible(&r, "120"), 0);
    press(&mut r, Key::End);
    assert_eq!(visible(&r, "1"), 0);
    assert_eq!(visible(&r, "120"), 2);
    assert_eq!(visible(&r, "122"), 1);
    press(&mut r, Key::Home);
    assert_eq!(visible(&r, "1"), 2);
    press(&mut r, Key::PageDown);
    assert_eq!(visible(&r, "1"), 0);
    press(&mut r, Key::End);
    let pos = r.widget("122").unwrap().center();
    r.click(pos);
    r.idle(5);
    assert_eq!(r.app.mounted, Some(right));
    let Editor::TextFile(doc) = r.editor(right) else {
        panic!()
    };
    let index = doc.text().find("终稿 122").unwrap();
    assert_eq!(doc.selection(), Selection::caret(index));
}

#[test]
fn formula_comparison_navigates_to_the_matching_sheet_in_the_other_tab() {
    use crate::editor::Editor;
    let (mut r, left) = Running::after(&[DocumentKind::Spreadsheet], DocumentKind::Spreadsheet);
    let right = r.app.host.workspace.tabs()[0].id;
    for (id, input, value) in [(left, "=2+1", "12"), (right, "=1+2", "14")] {
        let editor = r.editor(id);
        editor
            .command("cell.set", json!({"cell":"B2","input":value}))
            .unwrap();
        for row in 3..=29 {
            editor
                .command("cell.set", json!({"cell":format!("D{row}"),"input":input}))
                .unwrap();
        }
        editor
            .command("cell.set", json!({"cell":"BZ153","input":input}))
            .unwrap();
        editor
            .command("selection.set", json!({"cell":"A1"}))
            .unwrap();
    }
    r.idle(4);
    compare_from_tab_menu(&mut r);
    wait_for_label(&mut r, "B2 · ");
    let toggle = r.widget("仅对比公式").unwrap();
    r.click(toggle.center());
    wait_for_label(&mut r, "D3 · ");
    assert!(!r.labels().iter().any(|s| s.contains("BZ153 · ")));
    press(&mut r, Key::PageDown);
    assert!(!r.labels().iter().any(|s| s.contains("D3 · ")));
    press(&mut r, Key::Home);
    wait_for_label(&mut r, "D3 · ");
    press(&mut r, Key::End);
    wait_for_label(&mut r, "BZ153 · ");
    press(&mut r, Key::ArrowRight);
    press(&mut r, Key::Enter);
    r.idle(4);
    assert!(r.app.open_comparison.is_none());
    assert_eq!(r.app.mounted, Some(right));
    for (id, expected) in [(left, "A1"), (right, "BZ153")] {
        let Editor::Sheet(app) = r.editor(id) else {
            panic!()
        };
        assert_eq!(
            app.session.active().unwrap().selection.active.a1(),
            expected
        );
    }
}

#[test]
fn dismissing_compare_from_the_tab_menu_restores_input_to_the_document() {
    use crate::editor::Editor;
    let (mut r, active) = Running::after(&[DocumentKind::PlainText], DocumentKind::PlainText);
    r.type_text("审阅");
    compare_from_tab_menu(&mut r);
    r.pass(vec![egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    r.idle(5);
    assert!(r.app.open_comparison.is_none());
    assert_eq!(r.app.mounted, Some(active));
    r.pass(vec![egui::Event::Paste("完成".into())]);
    r.idle(2);
    let Editor::TextFile(doc) = r.editor(active) else {
        panic!()
    };
    assert_eq!(doc.text(), "审阅完成");
}

#[test]
fn comparing_unsaved_tabs_blocks_typing_and_can_jump_to_the_other_buffer() {
    use crate::editor::Editor;
    use weave_text_editor::edit::{Edit, Selection};
    let (mut r, left) = Running::after(&[DocumentKind::PlainText], DocumentKind::PlainText);
    let right = r.app.host.workspace.tabs()[0].id;
    let Editor::TextFile(other) = r.editor(right) else {
        panic!()
    };
    other.apply(Edit {
        range: 0..0,
        text: "相同\n多一行\n结尾".into(),
        selection: Selection::caret(0),
    });
    r.pass(vec![egui::Event::Paste("相同\n结尾".into())]);
    r.idle(3);
    r.app
        .actions
        .push_back(Action::CompareTabs([left, right], None));
    r.idle(8);
    assert!(r.app.open_comparison.is_some());
    r.pass(vec![egui::Event::Paste("不能写进去".into())]);
    r.idle(2);
    let link = r
        .widget("转到第 2 行")
        .unwrap_or_else(|| panic!("{:?}", r.labels()));
    r.click(link.center());
    r.idle(8);
    assert!(r.app.open_comparison.is_none());
    assert_eq!(r.app.mounted, Some(right));
    r.pass(vec![egui::Event::Paste("核对".into())]);
    r.idle(3);
    let Editor::TextFile(doc) = r.editor(right) else {
        panic!()
    };
    assert_eq!(doc.text(), "相同\n核对多一行\n结尾");
    let Editor::TextFile(doc) = r.editor(left) else {
        panic!()
    };
    assert_eq!(doc.text(), "相同\n结尾");
}

#[test]
fn choosing_a_content_match_in_the_active_tab_accepts_the_next_paste() {
    use crate::editor::Editor;
    let (mut r, id) = Running::new(DocumentKind::PlainText);
    r.type_text("前面 Atlas 标记");
    choose_match(&mut r, "Atlas", "前面 Atlas 标记");
    let Editor::TextFile(doc) = &r.app.host.documents[&id].editor else {
        panic!()
    };
    assert_eq!(&doc.text()[doc.selection().range()], "Atlas");
    r.pass(vec![egui::Event::Paste("核对".into())]);
    r.idle(3);
    let Editor::TextFile(doc) = &r.app.host.documents[&id].editor else {
        panic!()
    };
    assert_eq!(doc.text(), "前面 核对 标记");
}

#[test]
fn returning_to_the_origin_of_a_content_jump_accepts_the_first_paste() {
    use crate::editor::Editor;
    use weave_text_editor::edit::{Edit, Selection};
    let (mut r, origin) = Running::after(&[DocumentKind::PlainText], DocumentKind::PlainText);
    let first = r.app.host.workspace.tabs()[0].id;
    let Editor::TextFile(other) = r.editor(first) else {
        panic!()
    };
    other.apply(Edit {
        range: 0..0,
        text: "合同 Atlas 核对".into(),
        selection: Selection::caret(0),
    });
    r.type_text("原稿");
    choose_match(&mut r, "Atlas", "合同 Atlas 核对");
    assert_eq!(r.app.mounted, Some(first));
    let Editor::TextFile(other) = r.editor(first) else {
        panic!()
    };
    assert_eq!(&other.text()[other.selection().range()], "Atlas");
    r.app.actions.push_back(Action::Activate(origin));
    r.idle(8);
    assert_eq!(r.app.mounted, Some(origin));
    r.pass(vec![egui::Event::Paste("已审核".into())]);
    r.idle(3);
    let Editor::TextFile(source) = r.editor(origin) else {
        panic!()
    };
    assert_eq!(source.text(), "原稿已审核");
}

#[test]
fn choosing_a_pdf_hit_selects_only_the_matched_glyphs_on_the_right_page() {
    use crate::editor::Editor;
    use weave_cli::engines::{Doc, Kind};
    let mut fixture = Doc::blank(Kind::Pdf, None).unwrap();
    fixture
        .execute("page_insert_blank", json!({"at":2}))
        .unwrap();
    fixture
        .execute(
            "page_add_text",
            json!({"page":2,"text":"Atlas Launchpad summary","at":[50,690]}),
        )
        .unwrap();
    let Doc::Pdf { automation, .. } = fixture else {
        panic!()
    };
    let bytes = automation.session().docs()[0].bytes.as_ref().clone();
    let (mut r, source) = Running::new(DocumentKind::PlainText);
    let id = r
        .app
        .host
        .open_generated_pdf("Samples.pdf", bytes.clone(), None)
        .unwrap();
    r.idle(8);
    r.app.actions.push_back(Action::Activate(source));
    r.idle(5);
    choose_match(&mut r, "launchpad", "Atlas Launchpad summary");
    assert_eq!(r.app.mounted, Some(id));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        r.idle(2);
        let Editor::Pdf(app) = r.editor(id) else {
            panic!()
        };
        let (index, key) = app.active_ids().unwrap();
        let view = &app.views[index];
        if let Some(selected) = view.selected_text() {
            assert_eq!(selected, "Launchpad");
            assert_eq!(view.current, 1);
            assert_eq!(app.session.get(key).unwrap().bytes.as_ref(), &bytes);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "PDF selection did not appear"
        );
        std::thread::yield_now();
    }
}

#[test]
fn choosing_a_content_match_in_a_distant_cell_scrolls_both_axes_into_view() {
    use crate::editor::Editor;
    use gridcraft_engine::core::CellRef;
    let (mut r, id) = Running::new(DocumentKind::Spreadsheet);
    r.editor(id)
        .command(
            "cell.set",
            serde_json::json!({"cell":"BZ153","input":"Atlas 资金"}),
        )
        .unwrap();
    r.editor(id)
        .command("selection.set", serde_json::json!({"cell":"A1"}))
        .unwrap();
    r.idle(3);
    let visible = |editor: &Editor| {
        let Editor::Sheet(app) = editor else { panic!() };
        let model = app.session.active().unwrap().wb.active().unwrap();
        let geo = app.grid.geo.as_ref().unwrap();
        geo.cells.contains(
            geo.cell_rect(model, CellRef::parse("BZ153").unwrap())
                .center(),
        )
    };
    assert!(!visible(r.editor(id)));
    choose_match(&mut r, "资金", "Atlas 资金");
    assert!(visible(r.editor(id)));
}
