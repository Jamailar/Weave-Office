//! Only the open-tab view offers navigation and applying an individual
//! text change. Save conflicts stay read-only until the user returns to
//! the pending overwrite choice.
mod apply;
mod lines;
mod office;
mod open;
mod scroll;
use open::Side;
pub(super) use open::{OpenComparison, pair_for, reveal_line};
#[cfg(test)]
mod tests;

use super::*;
use crate::editor::Editor;
use crate::host::{DiskChange, SaveConflict};
use diff::MAX_BYTES;
#[cfg(test)]
use diff::MAX_LINES;
use weave_text_editor::file::{Format, decode, diff};

const MAX_CHARS: usize = 360;
const TOO_LARGE: &str = "仅预览不超过 4 MiB、10 万行的文本。请另存副本后对比。";
const CHANGED: &str = "磁盘版本已变化或无法读取。请重新检查文件。";
const INVALID: &str = "无法读取文本，请另存副本后对比。";

struct Preview(Result<Comparison, &'static str>);

/// The same read-only comparison is available from the external-edit notice
/// and from a save prompt. Neither can resolve a pending save or move tabs.
pub(super) struct DiskPreview(DiskView);

enum DiskView {
    Text(Box<Preview>),
    Fields(office::Viewer),
}

impl DiskPreview {
    pub(super) fn label(host: &Host, review: &SaveConflict) -> Option<&'static str> {
        if !matches!(review.change, DiskChange::Modified(_)) {
            return None;
        }
        host.documents.get(&review.tab)?;
        Some(if Preview::supported(host, review) {
            "对比文本"
        } else {
            "对比文档内容"
        })
    }

    pub(super) fn load(host: &Host, review: &SaveConflict) -> Self {
        if !Preview::supported(host, review)
            && let Some(tab) = host.workspace.tab(review.tab)
        {
            return Self(DiskView::Fields(office::Viewer::new(tab.kind)));
        }
        Self(DiskView::Text(Box::new(Preview::load(host, review))))
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, host: &Host, review: &SaveConflict) -> bool {
        match &mut self.0 {
            DiskView::Text(view) => view.show(ctx, &review.path),
            DiskView::Fields(view) => view.show(ctx, host, office::Sources::Disk(review)).0,
        }
    }
}

enum Choice {
    Stay,
    Back,
    Jump(TabId, usize),
    Apply,
}

struct Comparison {
    docs: [lines::Document; 2],
    groups: Vec<lines::Group>,
    scroll: scroll::Position,
    index: usize,
    confirming: bool,
}

#[derive(Clone, Debug)]
struct Row {
    number: usize,
    label: String,
    changed: std::ops::Range<usize>,
}

impl Row {
    fn text(&self, ui: &egui::Ui, color: Color32) -> egui::text::LayoutJob {
        marked_text(
            ui,
            &self.label,
            self.changed.clone(),
            color,
            egui::FontId::proportional(13.0),
        )
    }
}

pub(super) fn marked_text(
    ui: &egui::Ui,
    label: &str,
    changed: std::ops::Range<usize>,
    color: Color32,
    font: egui::FontId,
) -> egui::text::LayoutJob {
    use egui::{TextFormat, text::LayoutJob};
    let mut job = LayoutJob::default();
    for (slice, marked) in [
        (&label[..changed.start], false),
        (&label[changed.clone()], true),
        (&label[changed.end..], false),
    ] {
        if slice.is_empty() {
            continue;
        }
        let background = if marked {
            color.gamma_multiply(if ui.visuals().dark_mode { 0.27 } else { 0.18 })
        } else {
            Color32::TRANSPARENT
        };
        job.append(
            slice,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: ui.visuals().text_color(),
                background,
                ..Default::default()
            },
        );
    }
    job
}

pub(super) fn change_colors(dark: bool) -> [Color32; 2] {
    if dark {
        [
            Color32::from_rgb(139, 189, 255),
            Color32::from_rgb(121, 215, 178),
        ]
    } else {
        [
            Color32::from_rgb(19, 87, 170),
            Color32::from_rgb(2, 104, 78),
        ]
    }
}

fn source(editor: &Editor) -> Option<(&str, Format)> {
    editor
        .merge_source()
        .map(|(_, text, format)| (text, format))
}

fn encoding(format: Format) -> String {
    let label = format.encoding.label();
    if format.bom {
        format!("{label} BOM")
    } else {
        label.to_owned()
    }
}

// Keep the first differing character in view even in a minified file.
// Never shape a multi-megabyte line in an interactive frame.
fn excerpt(line: &str, other: &str) -> (String, std::ops::Range<usize>, bool) {
    excerpt_near_change(line, other, MAX_CHARS)
}

fn excerpt_near_change(
    line: &str,
    other: &str,
    compact_after: usize,
) -> (String, std::ops::Range<usize>, bool) {
    let common = line
        .chars()
        .zip(other.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let len = line.chars().count();
    let suffix = line
        .chars()
        .rev()
        .zip(other.chars().rev())
        .take(len.min(other.chars().count()) - common)
        .take_while(|(a, b)| a == b)
        .count();
    let start = if len > compact_after {
        common.saturating_sub(12)
    } else {
        0
    };
    let mut text = line.chars().skip(start);
    let mut out = if start > 0 {
        String::from("…")
    } else {
        String::new()
    };
    // Compute byte offsets after replacing whitespace markers. An edit
    // touching multibyte characters must still yield valid UTF-8 slices.
    let mut changed = 0..0;
    for (offset, c) in text.by_ref().take(MAX_CHARS).enumerate() {
        let at = start + offset;
        if at == common {
            changed = out.len()..out.len();
        }
        out.push(match c {
            '\n' => '↵',
            '\r' => '␍',
            '\t' => '⇥',
            other => other,
        });
        if at >= common && at < len - suffix {
            changed.end = out.len();
        }
    }
    let more = text.next().is_some();
    if more {
        out.push('…');
    }
    (out, changed, start != 0 || more)
}

impl Comparison {
    fn load(editor: &Editor, conflict: &SaveConflict) -> Result<Self, &'static str> {
        let (local, format) = source(editor).ok_or(INVALID)?;
        let DiskChange::Modified(version) = &conflict.change else {
            return Err(CHANGED);
        };
        if version.path() != conflict.path {
            return Err(CHANGED);
        }
        if local.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        let bytes = version.snapshot(MAX_BYTES).map_err(|e| {
            if e.kind() == std::io::ErrorKind::FileTooLarge {
                TOO_LARGE
            } else {
                CHANGED
            }
        })?;
        let (disk, disk_format) = decode(&bytes).map_err(|_| INVALID)?;
        if disk.contains('\0') {
            return Err(INVALID);
        }
        Self::between((local, format), (&disk, disk_format))
    }

    fn show(&mut self, ui: &mut egui::Ui, sides: Option<&[Side; 2]>) -> Option<(TabId, usize)> {
        let mut jump = None;
        let [left, right] = change_colors(ui.visuals().dark_mode);
        let count = self.groups.len();
        if count == 0 {
            dialog::body(
                ui,
                tr("统一换行符后，两边的文字相同。文件编码或换行格式仍可能不同。"),
            );
        } else {
            let keys = ui.input_mut(|i| {
                let mods = egui::Modifiers::NONE;
                (
                    i.consume_key(mods, Key::ArrowLeft),
                    i.consume_key(mods, Key::ArrowRight),
                )
            });
            ui.horizontal_wrapped(|ui| {
                let prev = ui
                    .add_enabled(self.index > 0, egui::Button::new(tr("上一处")))
                    .clicked();
                let next = ui
                    .add_enabled(self.index + 1 < count, egui::Button::new(tr("下一处")))
                    .clicked();
                if prev || keys.0 {
                    self.index = self.index.saturating_sub(1);
                }
                if next || keys.1 {
                    self.index = (self.index + 1).min(count - 1);
                }
                if count > 8 {
                    let mut one_based = self.index + 1;
                    if ui
                        .add(egui::DragValue::new(&mut one_based).range(1..=count))
                        .changed()
                    {
                        self.index = one_based.saturating_sub(1).min(count - 1);
                    }
                    ui.label(format!("/ {count}"));
                } else {
                    ui.label(format!("{} / {count}", self.index + 1));
                }
            });
        }
        let current = self.groups.get(self.index);
        ui.columns(2, |cols| {
            for (n, title, color) in [(0, "编辑中的内容", left), (1, "磁盘上的内容", right)]
            {
                let format = encoding(self.docs[n].format);
                let rows = current.map(|g| &g.lines[n]);
                let ui = &mut cols[n];
                if let Some(sides) = sides {
                    let side = &sides[n];
                    ui.add(
                        egui::Label::new(RichText::new(&side.label).strong().color(color))
                            .truncate(),
                    )
                    .on_hover_text(&side.path);
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format);
                        if let Some(group) = rows.filter(|r| !r.is_empty()) {
                            let number = group.start + 1;
                            let label = tr("转到第 {n} 行").replace("{n}", &number.to_string());
                            if ui.link(label).clicked() {
                                jump = Some((side.id, number));
                            }
                        }
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr(title)).strong().color(color));
                        ui.weak(format);
                    });
                }
            }
        });
        jump = self.show_rows(ui, sides, [left, right]).or(jump);
        if let Some(group) = self.groups.get(self.index) {
            dialog::body(
                ui,
                tr("仅显示不同的行。已统一换行符，↵ 表示换行，⇥ 表示制表符。"),
            );
            if group.shortened {
                dialog::body(ui, tr("长行只显示部分内容，省略处以 … 标记。"));
            }
        }
        jump
    }
}

impl Preview {
    pub(super) fn supported(host: &Host, conflict: &SaveConflict) -> bool {
        matches!(conflict.change, DiskChange::Modified(_))
            && host
                .documents
                .get(&conflict.tab)
                .is_some_and(|doc| source(&doc.editor).is_some())
    }

    pub(super) fn load(host: &Host, conflict: &SaveConflict) -> Self {
        Self(
            host.documents
                .get(&conflict.tab)
                .ok_or(CHANGED)
                .and_then(|doc| Comparison::load(&doc.editor, conflict)),
        )
    }

    /// True returns to the conflict dialog, never to a save action.
    pub(super) fn show(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        matches!(self.modal(ctx, Some(path), None), Choice::Back)
    }

    fn modal(
        &mut self,
        ctx: &egui::Context,
        path: Option<&Path>,
        sides: Option<&[Side; 2]>,
    ) -> Choice {
        if let Some(sides) = sides
            && let Ok(view) = &mut self.0
            && view.confirming
        {
            return view.confirm(ctx, sides);
        }
        let mut back = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let mut jump = None;
        let id = egui::Id::unique("weave-text-preview").with(sides.map(|s| (s[0].id, s[1].id)));
        egui::Modal::new(id)
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                ui.set_width((ctx.content_rect().width() - 76.0).clamp(260.0, 790.0));
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 138.0).max(80.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        dialog::header(ui, "对比文本");
                        if let Some(path) = path {
                            let name = tabs::display_path(path);
                            ui.add(egui::Label::new(RichText::new(&name).size(12.0)).truncate())
                                .on_hover_text(name);
                        }
                        match &mut self.0 {
                            Ok(view) => jump = view.show(ui, sides),
                            Err(message) => dialog::body(ui, tr(message)),
                        }
                    });
                dialog::footer(ui, |ui| {
                    let button = dialog::button(
                        ui,
                        if sides.is_some() { "关闭" } else { "返回" },
                        ButtonKind::Primary,
                    );
                    back |= button.clicked();
                    if sides.is_some()
                        && let Ok(view) = &mut self.0
                        && !view.groups.is_empty()
                        && dialog::button(ui, "采用右侧改动…", ButtonKind::Secondary).clicked()
                    {
                        view.confirming = true;
                        ctx.request_repaint();
                    }
                });
            });
        if back {
            Choice::Back
        } else if let Some((id, line)) = jump {
            Choice::Jump(id, line)
        } else {
            Choice::Stay
        }
    }
}
