//! A non-modal hint for an external edit. The user can keep typing,
//! compare without saving, or explicitly reopen a clean tab. The save
//! transaction always performs its own independent disk checks.
use super::*;
use crate::host::{DiskChange, SaveConflict};

mod merge;
mod worker;

#[derive(Default)]
pub(super) struct Watch {
    monitor: worker::Monitor,
    dialog: Option<Review>,
}

impl Watch {
    pub(super) fn reviewing(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.dialog = None;
    }

    pub(super) fn start_merge(
        &mut self,
        ctx: &egui::Context,
        host: &Host,
        request: SaveConflict,
    ) -> Result<(), String> {
        let view = merge::Review::start(ctx, host, request)?;
        self.dialog = Some(Review::Merge(Box::new(view)));
        Ok(())
    }
}

enum Review {
    Compare(SaveConflict, Box<compare::DiskPreview>),
    Merge(Box<merge::Review>),
    Reload(SaveConflict),
}

#[derive(Clone, Copy)]
enum Choice {
    Compare,
    Merge,
    Reload,
    Copy,
    Dismiss,
}

#[derive(Clone)]
pub(super) struct Request {
    review: SaveConflict,
    choice: Choice,
    focus: Option<egui::Id>,
}

impl WeaveApp {
    pub(super) fn show_external_notice(&mut self, ui: &mut egui::Ui) {
        let enabled = self.live_editor()
            && !self.host_dialog_open()
            && !self.editor_blocks_host_navigation()
            && !self.allow_exit;
        if !enabled || !ui.input(|i| i.focused) {
            self.external.monitor.pause();
        } else if ui.input(|i| i.pointer.any_released()) {
            // Pick up any result that arrived during the drag, even if
            // the editor otherwise has no reason to paint another frame.
            ui.ctx().request_repaint();
        } else if !ui.input(|i| i.pointer.any_down()) {
            // Never replace a button under a drag or between press and release.
            self.external.monitor.poll(ui.ctx(), &mut self.host);
        }
        let Some(id) = self.host.workspace.active() else {
            return;
        };
        let Some(review) = self.host.active().and_then(|doc| doc.review(id)) else {
            return;
        };
        let message = tr(match &review.change {
            DiskChange::Modified(_) => "文件已在外部修改",
            DiskChange::Missing => "找不到原文件",
            DiskChange::Redirected => "原路径已指向其他文件",
        });
        let title = self
            .host
            .workspace
            .tab(id)
            .map(|tab| tab.title.as_str())
            .unwrap_or_default();
        let heading = format!("{message}  ·  {title}");
        let mut choice = None;
        let compare = compare::DiskPreview::label(&self.host, &review);
        let can_reload = self.host.can_reload(id);
        let can_merge = self.host.can_merge(&review);
        let mut controls = |ui: &mut egui::Ui| {
            if let Some(label) = compare
                && ui.button(tr(label)).clicked()
            {
                choice = Some(Choice::Compare);
            }
            if can_reload && ui.button(tr("重新加载…")).clicked() {
                choice = Some(Choice::Reload);
            }
            if can_merge && ui.button(tr("合并副本…")).clicked() {
                choice = Some(Choice::Merge);
            }
            if ui.button(tr("另存副本")).clicked() {
                choice = Some(Choice::Copy);
            }
            if ui
                .button(tr("忽略本次"))
                .on_hover_text(tr("保留当前内容。保存时仍会检查磁盘版本。"))
                .clicked()
            {
                choice = Some(Choice::Dismiss);
            }
        };
        let style = crate::theme::style(ui.ctx());
        let fill = if style.visuals.dark_mode {
            Color32::from_rgb(39, 54, 73)
        } else {
            Color32::from_rgb(227, 240, 255)
        };
        let compact = ui.available_width() < 600.0;
        let focus_key = egui::Id::unique("external-edit-origin").with(id);
        let focus = ui.memory(|memory| memory.focused());
        let panel = egui::Panel::bottom("weave-external-notice")
            .exact_size(if compact { 59.0 } else { 34.0 })
            .frame(
                egui::Frame::NONE
                    .fill(fill)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.set_style(style);
                if !enabled {
                    ui.disable();
                }
                let label = |ui: &mut egui::Ui| {
                    let heading = ui
                        .add(egui::Label::new(RichText::new(heading).strong()).truncate())
                        .on_hover_text(tabs::display_path(&review.path));
                    ui.ctx().accesskit_node_builder(heading.id, |node| {
                        node.set_live(egui::accesskit::Live::Polite);
                    });
                };
                if compact {
                    label(ui);
                    ui.horizontal_wrapped(&mut controls);
                } else {
                    ui.horizontal_centered(|ui| {
                        controls(ui);
                        ui.separator();
                        label(ui);
                    });
                }
            });
        if enabled && panel.response.contains_pointer() && ui.input(|i| i.pointer.primary_pressed())
        {
            ui.data_mut(|data| data.insert_temp(focus_key, focus));
        }
        if let Some(choice) = choice {
            let focus = if ui.input(|i| i.pointer.primary_released()) {
                ui.data_mut(|data| data.remove_temp::<Option<egui::Id>>(focus_key))
                    .flatten()
            } else {
                focus
            };
            // Like a close request, let this frame's pending edits settle first.
            self.actions.push_back(Action::External(Box::new(Request {
                review,
                choice,
                focus,
            })));
        }
    }

    pub(super) fn review_external(
        &mut self,
        ctx: &egui::Context,
        request: Request,
    ) -> Result<(), String> {
        let Request {
            review,
            choice,
            focus,
        } = request;
        let id = review.tab;
        if self.host_dialog_open()
            || !self.live_editor()
            || self.editor_blocks_host_navigation()
            || self.mounted != Some(id)
            || self.host.active().and_then(|doc| doc.review(id)).as_ref() != Some(&review)
        {
            return Ok(());
        }
        match choice {
            Choice::Compare if compare::DiskPreview::label(&self.host, &review).is_some() => {
                let view = compare::DiskPreview::load(&self.host, &review);
                self.external.dialog = Some(Review::Compare(review, Box::new(view)));
            }
            Choice::Reload if self.host.can_reload(id) => {
                self.external.dialog = Some(Review::Reload(review));
            }
            Choice::Merge if self.host.can_merge(&review) => {
                self.external.start_merge(ctx, &self.host, review)?;
            }
            Choice::Copy => self.pick_save_path(id, true)?,
            Choice::Dismiss => {
                if let Some(doc) = self.host.active_mut() {
                    doc.dismiss_change();
                }
            }
            _ => return Ok(()),
        }
        if let Some(widget) = focus {
            self.dialog_focus = Some((id, Some(widget)));
        }
        Ok(())
    }

    pub(super) fn external_dialog(&mut self, ctx: &egui::Context) -> bool {
        let Some(review) = &mut self.external.dialog else {
            return false;
        };
        if self.error.is_some() {
            self.external.cancel();
            return false;
        }
        let close = match review {
            Review::Compare(review, preview) => preview.show(ctx, &self.host, review),
            Review::Merge(view) => match view.show(ctx, self.save_conflict.is_some()) {
                merge::Decision::Stay => false,
                merge::Decision::Cancel => true,
                merge::Decision::Create => {
                    match view.create(&mut self.host, self.save_conflict.as_ref()) {
                        Ok(id) => {
                            if self.save_conflict.is_some() {
                                self.cancel_conflicted_save();
                            }
                            // Mount the new tab only after the source has
                            // rendered without this modal. Parking its memory
                            // now would hide the caret when switching back.
                            if let Some(source) = self.mounted {
                                self.host.workspace.activate(source);
                            }
                            self.actions.push_front(Action::Activate(id));
                        }
                        Err(error) => self.error = Some(error),
                    }
                    true
                }
            },
            Review::Reload(review) => match confirm_reload(ctx, &review.path) {
                None => false,
                Some(false) => true,
                Some(true) => {
                    let tab = review.tab;
                    if self.mounted == Some(tab) {
                        match self.host.reload(ctx, review) {
                            Ok(()) => {
                                self.dialog_focus = None;
                                self.mounted = None;
                                self.pdf_image_notices.remove(&tab);
                                if let Some(recovery) = &mut self.recovery {
                                    recovery.forget(tab);
                                }
                                ctx.request_discard("loaded the reviewed disk revision");
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                    true
                }
            },
        };
        if close {
            self.external.cancel();
            ctx.request_repaint();
        }
        true
    }
}

fn confirm_reload(ctx: &egui::Context, path: &Path) -> Option<bool> {
    let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    let mut decision = None;
    egui::Modal::new(egui::Id::unique("weave-reload"))
        .frame(dialog::frame(ctx))
        .show(ctx, |ui| {
            dialog::prepare(ui);
            dialog::header(ui, "重新加载磁盘版本？");
            let name = tabs::display_path(path);
            ui.add(egui::Label::new(&name).truncate())
                .on_hover_text(name);
            dialog::body(
                ui,
                tr("将重新打开此文件并清除当前标签的撤销记录。其他标签保持不变。"),
            );
            dialog::footer(ui, |ui| {
                let load = dialog::button(ui, "重新加载", ButtonKind::Primary);
                let cancel = dialog::button(ui, "取消", ButtonKind::Secondary);
                if !load.has_focus() && !cancel.has_focus() {
                    cancel.request_focus();
                }
                if escape || cancel.clicked() {
                    decision = Some(false);
                } else if load.clicked() {
                    decision = Some(true);
                }
            });
        });
    decision
}
