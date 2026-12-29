//! Both versions share one vertical viewport, including on unequal
//! insertions. Horizontal scrolling remains independent for long lines.
use super::*;
use std::ops::Range;

const HEIGHT: f32 = 24.0;

#[derive(Default)]
pub(super) struct Position {
    pub group: usize,
    pub y: f32,
}

struct Column<'a> {
    view: &'a Comparison,
    group: &'a lines::Group,
    side: usize,
    color: Color32,
    tab: Option<TabId>,
}

impl Column<'_> {
    fn show(&self, ui: &mut egui::Ui, range: Range<usize>) -> Option<(TabId, usize)> {
        let mut jump = None;
        let lines = &self.group.lines[self.side];
        let alpha = if ui.visuals().dark_mode { 0.09 } else { 0.055 };
        egui::Frame::new()
            .fill(self.color.gamma_multiply(alpha))
            .corner_radius(3)
            .inner_margin(egui::Margin::symmetric(7, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(range.len() as f32 * HEIGHT);
                if lines.is_empty() {
                    ui.weak(tr("此处没有对应的行"));
                    return;
                }
                let width = lines.end.to_string().len().max(3);
                egui::ScrollArea::horizontal()
                    .id_salt(("diff-line", self.side, self.view.index))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for i in range.take_while(|i| *i < lines.len()) {
                            let row = self.view.row(self.group, self.side, i);
                            ui.horizontal(|ui| {
                                let number = RichText::new(format!("{:width$}", row.number))
                                    .monospace()
                                    .size(11.0)
                                    .color(self.color);
                                if let Some(tab) = self.tab {
                                    if ui
                                        .link(number)
                                        .on_hover_text(
                                            tr("转到第 {n} 行")
                                                .replace("{n}", &row.number.to_string()),
                                        )
                                        .clicked()
                                    {
                                        jump = Some((tab, row.number));
                                    }
                                } else {
                                    ui.label(number);
                                }
                                ui.add(
                                    egui::Label::new(row.text(ui, self.color))
                                        .extend()
                                        .selectable(true),
                                );
                            });
                        }
                    });
            });
        jump
    }
}

impl Comparison {
    pub(super) fn show_rows(
        &mut self,
        ui: &mut egui::Ui,
        sides: Option<&[Side; 2]>,
        colors: [Color32; 2],
    ) -> Option<(TabId, usize)> {
        let group = self.groups.get(self.index)?;
        let size = group.lines[0].len().max(group.lines[1].len());
        let height = (ui.ctx().content_rect().height() - 348.0).clamp(80.0, 380.0);
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("diff-rows", self.index))
            .animated(false)
            .auto_shrink([false, true])
            .max_height(height);
        let mut jump = None;
        let initial = self.scroll.group != self.index;
        let y = if initial { 0.0 } else { self.scroll.y };
        let max = (HEIGHT * size as f32 - height).max(0.0);
        let advance = (height - HEIGHT).max(HEIGHT);
        let mut to = initial.then_some(0.);
        if !ui.ctx().egui_wants_keyboard_input() {
            ui.input_mut(|input| {
                for (key, offset) in [
                    (Key::Home, 0.0),
                    (Key::End, max),
                    (Key::PageUp, y - advance),
                    (Key::PageDown, y + advance),
                    (Key::ArrowUp, y - HEIGHT),
                    (Key::ArrowDown, y + HEIGHT),
                ] {
                    if input.consume_key(egui::Modifiers::NONE, key) {
                        to = Some(offset.clamp(0.0, max));
                    }
                }
            });
        }
        if let Some(offset) = to {
            area = area.vertical_scroll_offset(offset);
        }
        let out = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().interact_size.y = HEIGHT;
            area.show_rows(ui, HEIGHT, size, |ui, range| {
                ui.columns(2, |columns| {
                    for (side, ui) in columns.iter_mut().enumerate() {
                        let column = Column {
                            view: self,
                            group,
                            side,
                            color: colors[side],
                            tab: sides.map(|s| s[side].id),
                        };
                        if let Some(found) = column.show(ui, range.clone()) {
                            jump = Some(found);
                        }
                    }
                });
            })
        });
        self.scroll = Position {
            group: self.index,
            y: out.inner.state.clamped_offset().y,
        };
        jump
    }
}
