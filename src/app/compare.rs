//! Read-only comparisons of two text buffers or a verified save conflict.
//! Only the open-tab view offers navigation. The conflict view always
//! returns to the pending overwrite choice.
mod diff;
mod open;
use open::Side;
pub(super) use open::{OpenComparison, pair_for, reveal_line};
#[cfg(test)]
mod tests;

use super::*;
use crate::editor::Editor;
use crate::host::{DiskChange, SaveConflict};
use weave_text_editor::file::{Format, decode};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_LINES: usize = 100_000;
const MAX_CHARS: usize = 360;
const TOO_LARGE: &str = "仅预览不超过 4 MiB、10 万行的文本。请另存副本后对比。";
const CHANGED: &str = "磁盘版本已变化或无法读取。请取消保存后重试。";
const INVALID: &str = "无法读取文本，请另存副本后对比。";

pub(super) struct Preview(Result<Comparison, &'static str>);

struct Comparison {
    local_format: String,
    disk_format: String,
    groups: Vec<Group>,
    index: usize,
}

struct Group {
    local: Vec<Row>,
    disk: Vec<Row>,
    shortened: bool,
}

#[derive(Debug)]
struct Row {
    number: usize,
    label: String,
    changed: std::ops::Range<usize>,
}

impl Row {
    fn text(&self, ui: &egui::Ui, color: Color32) -> egui::text::LayoutJob {
        use egui::{FontId, TextFormat, text::LayoutJob};
        let mut job = LayoutJob::default();
        for (slice, marked) in [
            (&self.label[..self.changed.start], false),
            (&self.label[self.changed.clone()], true),
            (&self.label[self.changed.end..], false),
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
                    font_id: FontId::proportional(13.0),
                    color: ui.visuals().text_color(),
                    background,
                    ..Default::default()
                },
            );
        }
        job
    }
}

fn source(editor: &Editor) -> Option<(&str, Format)> {
    match editor {
        Editor::TextFile(editor) => Some((editor.text(), editor.format())),
        Editor::Rich(editor) => Some((editor.text(), editor.source_format())),
        _ => None,
    }
}

fn encoding(format: Format) -> String {
    let label = format.encoding.label();
    if format.bom {
        format!("{label} BOM")
    } else {
        label.to_owned()
    }
}

fn lines(text: &str) -> Result<Vec<&str>, &'static str> {
    let rows: Vec<_> = text.split_inclusive('\n').take(MAX_LINES + 1).collect();
    if rows.len() > MAX_LINES {
        Err(TOO_LARGE)
    } else {
        Ok(rows)
    }
}

// Keep the first differing character in view even in a minified file.
// Never shape a multi-megabyte line in an interactive frame.
fn excerpt(line: &str, other: &str) -> (String, std::ops::Range<usize>, bool) {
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
    let start = if len > MAX_CHARS {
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

fn rows(first: usize, lines: &[&str], other: &[&str], shortened: &mut bool) -> Vec<Row> {
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let (label, changed, truncated) = excerpt(line, other.get(i).copied().unwrap_or(""));
            *shortened |= truncated;
            Row {
                number: first + i + 1,
                label,
                changed,
            }
        })
        .collect()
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

    fn between(
        (local, format): (&str, Format),
        (disk, disk_format): (&str, Format),
    ) -> Result<Self, &'static str> {
        if local.len() > MAX_BYTES || disk.len() > MAX_BYTES {
            return Err(TOO_LARGE);
        }
        let local = lines(local)?;
        let disk = lines(disk)?;
        let groups = diff::compare(&local, &disk)
            .into_iter()
            .map(|change| {
                let l = &local[change.local.clone()];
                let d = &disk[change.disk.clone()];
                let mut shortened = false;
                Group {
                    local: rows(change.local.start, l, d, &mut shortened),
                    disk: rows(change.disk.start, d, l, &mut shortened),
                    shortened,
                }
            })
            .collect();
        Ok(Self {
            local_format: encoding(format),
            disk_format: encoding(disk_format),
            groups,
            index: 0,
        })
    }

    fn show(&mut self, ui: &mut egui::Ui, sides: Option<&[Side; 2]>) -> Option<(TabId, usize)> {
        let mut jump = None;
        let dark = ui.visuals().dark_mode;
        let left = if dark {
            Color32::from_rgb(139, 189, 255)
        } else {
            Color32::from_rgb(19, 87, 170)
        };
        let right = if dark {
            Color32::from_rgb(121, 215, 178)
        } else {
            Color32::from_rgb(2, 104, 78)
        };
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
        let height = (ui.ctx().content_rect().height() - 280.0).clamp(80.0, 380.0);
        ui.columns(2, |cols| {
            for (n, title, format, rows, color) in [
                (
                    0,
                    "编辑中的内容",
                    &self.local_format,
                    current.map(|g| &g.local),
                    left,
                ),
                (
                    1,
                    "磁盘上的内容",
                    &self.disk_format,
                    current.map(|g| &g.disk),
                    right,
                ),
            ] {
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
                        if let Some(row) = rows.and_then(|r| r.first()) {
                            let label = tr("转到第 {n} 行").replace("{n}", &row.number.to_string());
                            if ui.link(label).clicked() {
                                jump = Some((side.id, row.number));
                            }
                        }
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tr(title)).strong().color(color));
                        ui.weak(format);
                    });
                }
                let Some(rows) = rows else {
                    continue;
                };
                let fill = color.gamma_multiply(if dark { 0.09 } else { 0.055 });
                egui::Frame::group(ui.style())
                    .fill(fill)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if rows.is_empty() {
                            ui.weak(tr("此处没有对应的行"));
                            return;
                        }
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.spacing_mut().interact_size.y = 20.0;
                        egui::ScrollArea::both()
                            .id_salt(("conflict-lines", n, self.index))
                            .auto_shrink([false, true])
                            .max_height(height.min(24.0 * rows.len() as f32 + 10.0))
                            .show_rows(ui, 20.0, rows.len(), |ui, range| {
                                for row in &rows[range] {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{:>3}", row.number))
                                                .size(11.0)
                                                .color(color),
                                        );
                                        ui.add(
                                            egui::Label::new(row.text(ui, color))
                                                .extend()
                                                .selectable(true),
                                        );
                                    });
                                }
                            });
                    });
            }
        });
        if let Some(group) = current {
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
        self.modal(ctx, Some(path), None).0
    }

    fn modal(
        &mut self,
        ctx: &egui::Context,
        path: Option<&Path>,
        sides: Option<&[Side; 2]>,
    ) -> (bool, Option<(TabId, usize)>) {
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
                });
            });
        (back, jump)
    }
}
