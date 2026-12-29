//! Applying a change is an ordinary editor operation. Only an explicit
//! confirmation in the open-tab viewer reaches it. No file IO is involved.
use super::*;
use weave_text_editor::edit::{Edit, Selection};

#[cfg(test)]
mod tests;

fn description(group: &lines::Group) -> String {
    let old = group.lines[0].len();
    let new = group.lines[1].len();
    let count = |n| match (language::current(), n) {
        (UiLanguage::En, 1) => String::from("1 line"),
        (UiLanguage::En, n) => format!("{n} lines"),
        _ => n.to_string(),
    };
    let sentence = match (old, new) {
        (0, _) => "从第 {start} 行起插入 {new} 行。",
        (_, 0) => "从第 {start} 行起删除 {old} 行。",
        _ => "从第 {start} 行起，将 {old} 行替换为右侧的 {new} 行。",
    };
    tr(sentence)
        .replace("{start}", &(group.lines[0].start + 1).to_string())
        .replace("{old}", &count(old))
        .replace("{new}", &count(new))
}

impl Comparison {
    pub(super) fn confirm(&mut self, ctx: &egui::Context, sides: &[Side; 2]) -> Choice {
        let Some(group) = self.groups.get(self.index) else {
            return Choice::Back;
        };
        let id = egui::Id::unique("weave-use-right").with((sides[0].id, sides[1].id));
        let mut cancel = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let mut apply = false;
        egui::Modal::new(id)
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 136.0).max(80.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        dialog::header(ui, "将这处改动应用到左侧？");
                        for (caption, side) in [("左侧目标", &sides[0]), ("右侧来源", &sides[1])]
                        {
                            ui.horizontal(|ui| {
                                ui.weak(tr(caption));
                                ui.add(
                                    egui::Label::new(RichText::new(&side.label).strong())
                                        .truncate(),
                                )
                                .on_hover_text(&side.path);
                            });
                        }
                        ui.label(description(group));
                        if group.shortened {
                            dialog::body(ui, tr("将应用完整的行，包括预览中省略的内容。"));
                        }
                        dialog::body(
                            ui,
                            tr("只修改左侧标签，可一步撤销。两个文件都不会自动保存。"),
                        );
                    });
                dialog::footer(ui, |ui| {
                    apply = dialog::button(ui, "应用改动", ButtonKind::Primary).clicked();
                    cancel |= dialog::button(ui, "取消", ButtonKind::Secondary).clicked();
                });
            });
        if cancel {
            self.confirming = false;
            ctx.request_repaint();
            Choice::Stay
        } else if apply {
            Choice::Apply
        } else {
            Choice::Stay
        }
    }

    pub(super) fn apply_right(&self, host: &mut Host, ids: [TabId; 2]) -> Option<usize> {
        // Tab ids are stable but there may have been a queued edit or a
        // reload. Both complete snapshots must still be current, including
        // the unshown part of any clipped line and the encoding choices.
        if ids[0] == ids[1] || host.workspace.active() != Some(ids[0]) {
            return None;
        }
        for (id, expected) in ids.iter().zip(&self.docs) {
            let found = source(&host.documents.get(id)?.editor)?;
            if found != (expected.text.as_str(), expected.format) {
                return None;
            }
        }
        let group = self.groups.get(self.index)?;
        let range = self.docs[0].bytes(&group.lines[0]);
        let from = self.docs[1].bytes(&group.lines[1]);
        let edit = Edit {
            selection: Selection::caret(range.start),
            range,
            text: self.docs[1].text[from].to_owned(),
        };
        match &mut host.documents.get_mut(&ids[0])?.editor {
            Editor::TextFile(editor) => editor.apply(edit),
            Editor::Rich(editor) => editor.apply(edit),
            _ => return None,
        }
        host.sync_dirty();
        Some(group.lines[0].start + 1)
    }
}
