//! Save All snapshots only the modified tabs. Each file follows the normal
//! checked save path, including conflict resolution and native file pickers.
//! Stopping never rolls back successful saves or closes a document.

use super::*;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub(super) struct Batch {
    pending: VecDeque<TabId>,
    total: usize,
    started: Instant,
}

impl Batch {
    pub(super) fn progress(&self) -> String {
        tr("已保存 {done} / {total}")
            .replace("{done}", &(self.total - self.pending.len()).to_string())
            .replace("{total}", &self.total.to_string())
    }
}

impl WeaveApp {
    /// Advance only the current document and clear the batch on the final save.
    pub(super) fn finish_batch_item(&mut self, id: TabId) {
        if let Some(batch) = &mut self.save_all
            && batch.pending.front() == Some(&id)
        {
            batch.pending.pop_front();
            if batch.pending.is_empty() {
                self.save_all = None;
            }
        }
    }

    pub(super) fn begin_save_all(&mut self) -> Result<(), String> {
        if self.host_dialog_open() || self.editor_blocks_host_navigation() {
            return Ok(());
        }
        let ids: Vec<_> = self
            .host
            .workspace
            .tabs()
            .iter()
            .filter(|tab| self.host.dirty(tab.id))
            .map(|tab| tab.id)
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        if let Some(id) = self.host.pending_background(&ids) {
            return Err(self.busy_save_message(id));
        }
        self.save_all = Some(Batch {
            total: ids.len(),
            pending: ids.into(),
            started: Instant::now(),
        });
        Ok(())
    }

    fn save_label(&self, id: TabId) -> String {
        self.host
            .workspace
            .tab(id)
            .map(|tab| tabs::caption(&self.host.workspace, tab).into_owned())
            .unwrap_or_else(|| tr("文档").to_owned())
    }

    fn busy_save_message(&self, id: TabId) -> String {
        tr("“{title}”仍在处理中，请稍后再保存。").replace("{title}", &self.save_label(id))
    }

    pub(super) fn advance_save_all(&mut self, ctx: &egui::Context) {
        let Some(batch) = &self.save_all else {
            return;
        };
        if !self.file_dialogs.is_empty() || self.save_conflict.is_some() {
            return;
        }
        let mut stop = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape));
        if batch.started.elapsed() >= Duration::from_millis(180) {
            let title = self.save_label(batch.pending[0]);
            egui::Modal::new(egui::Id::unique("weave-save-all"))
                .frame(dialog::frame(ctx))
                .show(ctx, |ui| {
                    dialog::prepare(ui);
                    dialog::header(ui, "全部保存");
                    ui.add(egui::Label::new(title).truncate());
                    let fraction = (batch.total - batch.pending.len()) as f32 / batch.total as f32;
                    ui.add(egui::ProgressBar::new(fraction).text(batch.progress()));
                    dialog::body(ui, tr("停止后，已保存的文件会保留，其他修改仍可继续编辑。"));
                    dialog::footer(ui, |ui| {
                        stop |= dialog::button(ui, "停止", ButtonKind::Secondary).clicked();
                    });
                });
        }
        ctx.request_repaint();
        if stop {
            self.save_all = None;
            return;
        }

        // Yield between files in a slow batch. Only a completed checked
        // write consumes the front ID, including after a picker or conflict.
        let start = Instant::now();
        while let Some(id) = self
            .save_all
            .as_ref()
            .and_then(|batch| batch.pending.front())
            .copied()
        {
            if self.host.pending_background(&[id]).is_some() {
                self.error = Some(self.busy_save_message(id));
                self.save_all = None;
                break;
            }
            if !self.host.dirty(id) {
                // A document already saved by its owner needs no second write.
                self.finish_batch_item(id);
                continue;
            }
            match self.save(id, false) {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => {
                    self.error = Some(format!(
                        "{}\n{}\n\n{error}",
                        self.save_all
                            .as_ref()
                            .map(Batch::progress)
                            .unwrap_or_default(),
                        self.save_label(id)
                    ));
                    self.save_all = None;
                    break;
                }
            }
            if start.elapsed() >= Duration::from_millis(8) {
                break;
            }
        }
    }
}
