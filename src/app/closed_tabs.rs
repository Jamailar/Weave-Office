//! Session-only tab history. Store a saved path and tab position, never an
//! editor, its unsaved contents, a recovery origin, or an undo stack.
use super::*;
use weave_workspace::CloseResult;

#[derive(Default)]
pub(super) struct ClosedTabs(VecDeque<(PathBuf, usize)>);

impl ClosedTabs {
    pub(super) fn available(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn forget(&mut self, path: &Path) {
        self.0.retain(|(closed, _)| closed != path);
    }

    fn record(&mut self, path: PathBuf, index: usize) {
        self.forget(&path);
        self.0.push_front((path, index));
        self.0.truncate(16);
    }
}

impl WeaveApp {
    /// Called only after the entire close plan succeeded. A cancelled
    /// multi-tab close must not put any of the still-open files in history.
    pub(super) fn close_approved_tab(&mut self, id: TabId, quit: bool, discard: bool) -> bool {
        let previous = if quit || !self.settings.remember_recent {
            None
        } else {
            self.host
                .workspace
                .tabs()
                .iter()
                .enumerate()
                .find(|(_, tab)| tab.id == id)
                .and_then(|(index, tab)| tab.path.clone().map(|path| (path, index)))
        };
        match self.host.close(id, discard) {
            CloseResult::Closed => {
                if let Some((path, index)) = previous {
                    self.closed_tabs.record(path, index);
                }
            }
            CloseResult::NeedsSave => {
                self.error = Some(tr("文件仍在处理中，请稍后再关闭。").into());
                return false;
            }
            CloseResult::Missing => {}
        }
        self.panes.forget(id);
        self.pdf_image_notices.remove(&id);
        true
    }

    pub(super) fn reopen_closed_tab(&mut self) -> Result<(), String> {
        // Consume even a stale entry. The next shortcut can then reach
        // older files without repeatedly failing on a missing path.
        let Some((path, index)) = self.closed_tabs.0.pop_front() else {
            return Ok(());
        };
        let count = self.host.workspace.tabs().len();
        let id = self.open_path(&path)?;
        let tabs = self.host.workspace.tabs();
        // If the path already resolves to a live tab, just activate it.
        if tabs.len() > count && index < count {
            self.host.workspace.reorder(id, tabs[index].id);
        }
        Ok(())
    }

    pub(super) fn open_path(&mut self, path: &Path) -> Result<TabId, String> {
        let id = self
            .host
            .open(path)
            .map_err(|error| format!("{} “{}”\n{error}", tr("无法打开文件"), path.display()))?;
        self.reveal_tab = Some(id);
        if let Some(path) = self.host.path(id).map(Path::to_path_buf) {
            self.remember(path);
        }
        self.panes.present(Some(id));
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;
    use crate::editor::Editor;
    use std::fs;
    use weave_text_editor::edit::{Edit, Selection};

    fn open(app: &mut WeaveApp, dir: &Path, name: &str) -> TabId {
        let path = dir.join(name);
        fs::write(&path, name).unwrap();
        app.open_path(&path).unwrap()
    }

    fn names(app: &WeaveApp) -> Vec<&str> {
        app.host
            .workspace
            .tabs()
            .iter()
            .map(|tab| tab.title.as_str())
            .collect()
    }

    #[test]
    fn a_group_reopens_in_reverse_close_order_at_the_old_positions() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = test_app(Host::default());
        let first = open(&mut app, temp.path(), "a.md");
        let second = open(&mut app, temp.path(), "b.txt");
        let third = open(&mut app, temp.path(), "c.md");
        let fourth = open(&mut app, temp.path(), "d.txt");
        let ctx = egui::Context::default();
        app.close_plan = Some(ClosePlan {
            ids: vec![first, second, fourth],
            index: 3,
            quit: false,
            ..Default::default()
        });
        app.advance_close(&ctx);
        assert_eq!(app.host.workspace.active(), Some(third));
        assert_eq!(names(&app), ["c.md"]);
        app.reopen_closed_tab().unwrap();
        assert_eq!(names(&app), ["c.md", "d.txt"]);
        app.reopen_closed_tab().unwrap();
        assert_eq!(names(&app), ["b.txt", "c.md", "d.txt"]);
        app.reopen_closed_tab().unwrap();
        assert_eq!(names(&app), ["a.md", "b.txt", "c.md", "d.txt"]);
        let active = app.host.workspace.active().unwrap();
        assert_ne!(active, first);
        assert_eq!(app.host.workspace.tabs()[0].id, active);
        assert_eq!(app.panes.focused_tab(), Some(active));
        assert_eq!(app.reveal_tab, Some(active));
        assert!(!app.closed_tabs.available());
    }

    #[test]
    fn only_saved_paths_are_reopened_and_discarded_edits_stay_discarded() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = test_app(Host::default());
        let id = open(&mut app, temp.path(), "原稿.txt");
        let Editor::TextFile(text) = &mut app.host.active_mut().unwrap().editor else {
            panic!()
        };
        text.apply(Edit {
            range: 0..0,
            text: "draft".into(),
            selection: Selection::caret(5),
        });
        assert!(app.host.dirty(id));
        app.begin_close(Some(id), false);
        app.mounted = Some(id);
        app.advance_close(&egui::Context::default());
        assert_eq!(app.close_prompt, Some(id));
        assert!(!app.closed_tabs.available());
        // Decline to close. No tab has actually closed.
        app.close_prompt = None;
        app.close_plan = None;
        app.reopen_closed_tab().unwrap();
        assert!(app.host.dirty(id));
        // After an explicit discard the next open reads the file again.
        assert!(app.close_approved_tab(id, false, true));
        let blank = app.host.new_document(DocumentKind::PlainText).unwrap();
        assert!(app.close_approved_tab(blank, false, true));
        fs::write(temp.path().join("原稿.txt"), "current").unwrap();
        app.reopen_closed_tab().unwrap();
        assert_eq!(names(&app), ["原稿.txt"]);
        let Editor::TextFile(text) = &app.host.active().unwrap().editor else {
            panic!()
        };
        assert_eq!(text.text(), "current");
        assert!(!app.closed_tabs.available());
    }

    #[test]
    fn missing_files_do_not_block_older_history_and_manual_open_removes_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = test_app(Host::default());
        let a = open(&mut app, dir.path(), "a.txt");
        let b = open(&mut app, dir.path(), "b.txt");
        let c = open(&mut app, dir.path(), "c.txt");
        for id in [a, b, c] {
            assert!(app.close_approved_tab(id, false, true));
        }
        app.open_path(&dir.path().join("b.txt")).unwrap();
        fs::remove_file(dir.path().join("c.txt")).unwrap();
        assert!(app.reopen_closed_tab().unwrap_err().contains("c.txt"));
        assert_eq!(names(&app), ["b.txt"]);
        app.reopen_closed_tab().unwrap();
        assert_eq!(names(&app), ["a.txt", "b.txt"]);
        assert!(!app.closed_tabs.available());
    }

    #[test]
    fn history_is_bounded_by_distinct_path_and_does_not_persist() {
        let mut app = test_app(Host::default());
        for i in 0..40 {
            app.closed_tabs.record(format!("file-{i}").into(), i);
        }
        app.closed_tabs.record("file-30".into(), 8);
        assert_eq!(app.closed_tabs.0.len(), 16);
        assert_eq!(app.closed_tabs.0.front().unwrap().1, 8);
        assert_eq!(app.closed_tabs.0.back().unwrap().1, 24);
        assert!(
            !serde_json::to_string(&app.settings)
                .unwrap()
                .contains("file-30")
        );
    }

    #[test]
    fn keyboard_and_menu_reopen_through_the_host_and_leave_shift_t_to_the_editor() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = test_app(Host::default());
        let id = open(&mut app, temp.path(), "closed.txt");
        assert!(app.close_approved_tab(id, false, true));
        let ctx = egui::Context::default();
        let shifted = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            pressed: true,
            repeat: false,
        };
        ctx.begin_pass(egui::RawInput {
            events: vec![shifted(Key::T), shifted(Key::R)],
            ..Default::default()
        });
        app.shortcuts(&ctx);
        assert_eq!(ctx.input(|i| i.events.clone()), [shifted(Key::T)]);
        app.process_actions(&ctx);
        assert_eq!(names(&app), ["closed.txt"]);
        ctx.end_pass().textures_delta.clear();
        assert!(app.close_approved_tab(app.host.workspace.active().unwrap(), false, true));
        app.dispatch_requests(
            &ctx,
            vec![("file.reopen_closed".into(), serde_json::Value::Null)],
        );
        app.process_actions(&ctx);
        assert_eq!(names(&app), ["closed.txt"]);
        assert!(!app.closed_tabs.available());
        assert!(matches!(
            commands::classify("file.reopen_closed", &json!({"path":"other.txt"})),
            HostRequest::Unsupported { .. }
        ));
    }
}
