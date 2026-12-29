//! A close is a two-phase operation. Check and ask about the whole group
//! first. Remove nothing until all the user's choices have been collected.
use super::*;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct ClosePlan {
    pub(super) ids: Vec<TabId>,
    pub(super) index: usize,
    pub(super) quit: bool,
    pub(super) discarded: HashSet<TabId>,
}

impl ClosePlan {
    pub(super) fn new(ids: Vec<TabId>, quit: bool) -> Self {
        Self {
            ids,
            quit,
            ..Self::default()
        }
    }

    pub(super) fn discard(&mut self, id: TabId) {
        if self.ids.get(self.index) == Some(&id) {
            self.discarded.insert(id);
            self.index += 1;
        }
    }
}

pub(super) enum WindowClose {
    Tab(TabId),
    Quit,
}

impl WeaveApp {
    pub(super) fn begin_close(&mut self, id: Option<TabId>, quit: bool) {
        if !self.receive_sheet_transfers() {
            return;
        }
        if self
            .print_dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.can_close())
        {
            return;
        }
        self.print_dialog = None;
        self.open_comparison = None;
        self.external.cancel();
        self.save_all = None;
        self.actions
            .retain(|action| !matches!(action, Action::SaveAll | Action::External(_)));
        self.save_conflict = None;
        self.conflict_preview = None;
        self.cancel_file_dialogs();
        self.receive_generated();
        let ids: Vec<_> = id.map(|id| vec![id]).unwrap_or_else(|| {
            self.host
                .workspace
                .tabs()
                .iter()
                .map(|tab| tab.id)
                .collect()
        });
        self.host.prepare_close(&ids);
        if self.stop_close_for_background(&ids) {
            return;
        }
        if let Some(plan) = &mut self.close_plan {
            if quit && !plan.quit {
                *plan = ClosePlan::new(ids, true);
                self.close_prompt = None;
                self.close_focus = None;
            }
            return;
        }
        self.new_picker = false;
        self.preferences = false;
        self.about = false;
        self.close_plan = Some(ClosePlan::new(ids, quit));
    }
    pub(super) fn stop_close_for_background(&mut self, ids: &[TabId]) -> bool {
        let Some(id) = self.host.pending_background(ids) else {
            return false;
        };
        let title = self
            .host
            .workspace
            .tab(id)
            .map(|tab| tab.title.as_str())
            .unwrap_or(tr("文档"));
        self.error = Some(format!(
            "“{title}”仍有后台任务或待处理的结果。请等待完成，或回到该标签完成处理后再关闭。"
        ));
        self.close_plan = None;
        self.close_prompt = None;
        self.close_focus = None;
        true
    }
    /// A close plan freezes input and checks dirty flags before the editor runs.
    /// Let edits delivered alongside the close request reach the document first.
    pub(super) fn window_close(&mut self, ctx: &egui::Context, request: WindowClose) {
        if !self.host_dialog_open()
            && self.live_editor()
            && ctx.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Text(_)
                            | egui::Event::Paste(_)
                            | egui::Event::Cut
                            | egui::Event::Ime(_)
                            | egui::Event::Key { pressed: true, .. }
                    )
                })
            })
        {
            if !matches!(self.close_after_input, Some(WindowClose::Quit)) {
                self.close_after_input = Some(request);
            }
            ctx.request_repaint();
        } else {
            self.start_window_close(request);
        }
    }
    pub(super) fn start_window_close(&mut self, request: WindowClose) {
        match request {
            WindowClose::Tab(id) => self.begin_close(Some(id), false),
            WindowClose::Quit => self.begin_close(None, true),
        }
    }
    pub(super) fn request_quit(&mut self, ctx: &egui::Context) {
        crate::native_file_panel::reveal_app();
        self.window_close(ctx, WindowClose::Quit);
        // Native menu and Dock quit also arrive while eframe suspends UI for hidden windows.
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }
    pub(super) fn receive_generated(&mut self) {
        let before = self.host.workspace.tabs().len();
        let errors = self.host.receive_generated_pdfs();
        if self.host.workspace.tabs().len() != before || !errors.is_empty() {
            // Previous save/discard choices covered an older set of files and source content.
            // Keep the entire workspace when a derived document arrives during a close scan.
            self.close_plan = None;
            self.close_prompt = None;
            self.close_focus = None;
        }
        if let Some(error) = errors.into_iter().next_back() {
            self.error = Some(error);
        }
    }
    pub(super) fn advance_close(&mut self, ctx: &egui::Context) {
        if !self.receive_sheet_transfers() {
            return;
        }
        if !self.file_dialogs.is_empty() || self.save_conflict.is_some() {
            return;
        }
        self.receive_generated();
        let Some(mut plan) = self.close_plan.take() else {
            return;
        };
        if self.stop_close_for_background(&plan.ids) {
            return;
        }
        if self.close_prompt.is_some() {
            self.close_plan = Some(plan);
            return;
        }
        if plan.index >= plan.ids.len() {
            // Check the entire group again before removing even one tab.
            // A delayed editor result can dirty a previously clean document
            // while a later save prompt is waiting for the user's decision.
            if let Some(index) = plan
                .ids
                .iter()
                .position(|id| !plan.discarded.contains(id) && self.host.dirty(*id))
            {
                plan.index = index;
            } else {
                for &id in &plan.ids {
                    if !self.close_approved_tab(id, plan.quit, plan.discarded.contains(&id)) {
                        self.collapse_panes_after_close();
                        return;
                    }
                }
                self.collapse_panes_after_close();
                if plan.quit {
                    self.allow_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return;
            }
        }
        while let Some(&id) = plan.ids.get(plan.index) {
            if plan.discarded.contains(&id) {
                plan.index += 1;
                continue;
            }
            // Every editor can flush without a mounted UI. Check for drafts
            // *before* flushing so Don't Save remains available for rejected
            // cell edits and PDF comments that require an explicit Post.
            if !self.host.dirty(id) {
                let Some(doc) = self.host.documents.get_mut(&id) else {
                    plan.index += 1;
                    continue;
                };
                if let Err(error) = doc.editor.flush() {
                    self.host.workspace.activate(id);
                    self.error = Some(error);
                    ctx.request_repaint();
                    return;
                }
                if !self.host.dirty(id) {
                    plan.index += 1;
                    continue;
                }
            }
            // Mount only a tab that needs a decision. Closing a clean
            // background tab must not steal focus from the active document.
            if self.host.workspace.active() != Some(id) {
                self.host.workspace.activate(id);
            } else if self.mounted == Some(id) {
                self.close_prompt = Some(id);
            }
            break;
        }
        // One pass for late background work, file requests and transfers.
        self.close_plan = Some(plan);
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::test_app;

    #[test]
    fn a_whole_group_of_clean_tabs_takes_two_passes_and_keeps_focus() {
        let mut host = Host::default();
        let mut group = Vec::new();
        for _ in 0..120 {
            group.push(host.new_text_file("txt").unwrap());
        }
        let keep = group.remove(47);
        host.workspace.activate(keep);
        let mut app = test_app(host);
        app.panes.present(Some(keep));
        let ctx = egui::Context::default();
        app.actions.push_back(Action::Close(group, false));
        app.process_actions(&ctx);
        app.advance_close(&ctx);
        assert_eq!(app.host.workspace.active(), Some(keep));
        assert_eq!(app.mounted, Some(keep));
        assert_eq!(app.host.documents.len(), 120);
        assert_eq!(app.close_plan.as_ref().unwrap().index, 119);
        app.advance_close(&ctx);
        assert!(app.close_plan.is_none());
        assert_eq!(app.host.documents.len(), 1);
        assert_eq!(app.host.workspace.active(), Some(keep));
        assert_eq!(app.panes.focused_tab(), Some(keep));
        assert_eq!(app.mounted, Some(keep));
        assert!(app.error.is_none());
        assert!(!app.allow_exit);
    }

    #[test]
    fn a_late_edit_stops_the_whole_group_even_after_another_tab_was_discarded() {
        let mut host = Host::default();
        let first = host.new_text_file("txt").unwrap();
        let second = host.new_document(DocumentKind::Text).unwrap();
        let last = host.new_document(DocumentKind::Text).unwrap();
        host.active_mut()
            .unwrap()
            .editor
            .command("text.insert", json!({"text":"discard this"}))
            .unwrap();
        let mut app = test_app(host);
        let ctx = egui::Context::default();
        app.begin_close(None, true);
        app.advance_close(&ctx);
        assert_eq!(app.close_prompt.take(), Some(last));
        app.close_plan.as_mut().unwrap().discard(last);
        app.host
            .documents
            .get_mut(&second)
            .unwrap()
            .editor
            .command("text.insert", json!({"text":"late change"}))
            .unwrap();
        app.advance_close(&ctx);
        assert_eq!(app.host.workspace.active(), Some(second));
        assert_eq!(app.host.documents.len(), 3);
        assert!(app.host.documents.contains_key(&first));
        assert!(app.host.dirty(last));
        assert!(!app.allow_exit);
        app.mount_active(&ctx).unwrap();
        app.advance_close(&ctx);
        assert_eq!(app.close_prompt.take(), Some(second));
        // Cancel. Neither an earlier approval nor a clean scan closes any tab.
        app.close_plan = None;
        assert_eq!(app.host.documents.len(), 3);
        assert!(app.host.dirty(second));
        assert!(!app.closed_tabs.available());
    }

    #[test]
    fn expanding_a_partial_close_to_quit_forgets_prior_discard_choices() {
        let mut host = Host::default();
        let first = host.new_text_file("txt").unwrap();
        let second = host.new_document(DocumentKind::Text).unwrap();
        host.active_mut()
            .unwrap()
            .editor
            .command("text.insert", json!({"text":"draft"}))
            .unwrap();
        let mut app = test_app(host);
        let ctx = egui::Context::default();
        app.begin_close(Some(second), false);
        app.advance_close(&ctx);
        assert_eq!(app.close_prompt.take(), Some(second));
        app.close_plan.as_mut().unwrap().discard(second);
        app.begin_close(None, true);
        app.advance_close(&ctx);
        assert_eq!(app.close_plan.as_ref().unwrap().ids, [first, second]);
        assert_eq!(app.close_prompt, Some(second));
        assert!(app.host.dirty(second));
        assert!(!app.allow_exit);
    }
}
