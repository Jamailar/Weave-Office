use super::*;
use egui::{FontId, Rect, Sense, text::LayoutJob, vec2};

const HEIGHT: f32 = 50.0;
const LABELS: [&str; 4] = ["全部差异", "新增", "修改", "删除"];

fn columns(rect: Rect) -> [Rect; 3] {
    let name = (rect.width() * 0.30).min(228.0);
    let split = rect.center().x + name / 2.0;
    let area = |left, right| Rect::from_x_y_ranges(left..=right, rect.y_range());
    [
        area(rect.left(), rect.left() + name),
        area(rect.left() + name, split),
        area(split, rect.right()),
    ]
}

fn paint(ui: &egui::Ui, rect: Rect, mut job: LayoutJob) {
    job.wrap.max_width = (rect.width() - 14.0).max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let pos = rect.left_center() + vec2(7.0, -galley.size().y * 0.5);
    ui.painter().galley(pos, galley, ui.visuals().text_color());
}

fn label(ui: &egui::Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    let job = LayoutJob::simple(
        text.to_owned(),
        FontId::proportional(size),
        color,
        rect.width(),
    );
    paint(ui, rect, job);
}

fn header(ui: &mut egui::Ui, sides: &[Column<'_>; 2]) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let parts = columns(rect);
    ui.painter()
        .rect_filled(rect, 5, ui.visuals().faint_bg_color);
    label(
        ui,
        parts[0],
        tr("位置"),
        12.0,
        ui.visuals().weak_text_color(),
    );
    for i in 0..2 {
        let cell = parts[i + 1];
        label(ui, cell, sides[i].label, 13.0, ui.visuals().text_color());
        let response = ui.interact(cell, response.id.with(i), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, sides[i].label));
        response.on_hover_text(sides[i].path);
    }
}

impl Entry {
    fn position(&self) -> String {
        use weave_cli::content::Location;
        if let [Some(left), Some(right)] = &self.cells
            && let (Location::Cell { name: a, cell, .. }, Location::Cell { name: b, .. }) =
                (&left.hit.location, &right.hit.location)
            && a != b
        {
            return format!("{cell} · {a} → {b}");
        }
        let Some(cell) = self.cells.iter().flatten().next() else {
            return String::new();
        };
        describe_location(&cell.hit.location, cell.hit.line, cell.hit.column)
    }

    fn row(
        &self,
        ui: &mut egui::Ui,
        sides: &[Column<'_>; 2],
        selected: Option<usize>,
    ) -> Option<usize> {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
        let parts = columns(rect);
        let title = self.position();
        let status = tr(LABELS[self.kind]);
        let ink = ui.visuals().text_color();
        let weak = ui.visuals().weak_text_color();
        let colors = if ui.visuals().dark_mode {
            [
                Color32::from_rgb(146, 193, 255),
                Color32::from_rgb(124, 218, 174),
            ]
        } else {
            [
                Color32::from_rgb(23, 88, 170),
                Color32::from_rgb(5, 110, 80),
            ]
        };
        label(ui, parts[0].translate(vec2(0.0, -9.0)), &title, 12.5, ink);
        label(ui, parts[0].translate(vec2(0.0, 10.0)), status, 11.0, weak);
        ui.interact(parts[0], response.id.with("path"), Sense::hover())
            .on_hover_text(&title);
        let mut clicked = None;
        for i in 0..2 {
            let cell_rect = parts[i + 1].shrink2(vec2(2.0, 3.0));
            let Some(cell) = &self.cells[i] else {
                label(ui, cell_rect, "—", 13.0, weak);
                continue;
            };
            let link = sides[i].target.is_some();
            let button = ui.interact(
                cell_rect,
                response.id.with(i),
                if link { Sense::click() } else { Sense::hover() },
            );
            let active = selected == Some(i);
            let color = colors[i];
            let fill = if button.hovered() {
                0.16
            } else if active {
                0.11
            } else {
                0.045
            };
            ui.painter()
                .rect_filled(cell_rect, 4, color.gamma_multiply(fill));
            if active || button.has_focus() {
                ui.painter()
                    .rect_stroke(cell_rect, 4, (1.25, color), egui::StrokeKind::Inside);
            }
            paint(ui, cell_rect, cell.sample.text(ui, color));
            button.widget_info(|| {
                egui::WidgetInfo::selected(
                    if link {
                        egui::Role::Button
                    } else {
                        egui::Role::Label
                    },
                    true,
                    active,
                    format!(
                        "{} · {} · {} · {}",
                        sides[i].label, status, title, cell.sample.label
                    ),
                )
            });
            let button = if link {
                button.on_hover_cursor(egui::CursorIcon::PointingHand)
            } else {
                button
            };
            let response = button.on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                ui.label(RichText::new(sides[i].label).strong());
                ui.label(&title);
                ui.add(egui::Label::new(cell.sample.text(ui, color)).wrap());
            });
            if response.clicked() {
                clicked = Some(i);
            }
        }
        clicked
    }
}

impl Results {
    pub(super) fn filter(&mut self, filter: usize) {
        self.filter = filter;
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| filter == 0 || kind(r) == filter)
            .map(|(i, _)| i)
            .collect();
        self.current = 0;
        self.scroll = true;
        self.snap_column();
    }

    fn snap_column(&mut self) {
        if let Some(&index) = self.visible.get(self.current) {
            let row = &self.rows[index];
            if row.before.is_none() {
                self.column = 1;
            } else if row.after.is_none() {
                self.column = 0;
            }
        }
    }

    pub(super) fn table(
        &mut self,
        ui: &mut egui::Ui,
        sides: &[Column<'_>; 2],
        formulas: bool,
    ) -> Option<(TabId, Hit)> {
        if self.rows.is_empty() {
            header(ui, sides);
            ui.label(tr("在上述范围内，两边的文字相同。"));
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            for (i, label) in LABELS.iter().enumerate() {
                if self.counts[i] == 0 {
                    continue;
                }
                let title = format!("{}  {}", tr(label), self.counts[i]);
                if ui.selectable_label(self.filter == i, title).clicked() {
                    self.filter(i);
                }
            }
        });
        let space = (ui.ctx().content_rect().height() - 338.0).clamp(HEIGHT, 480.0);
        let page = (space / HEIGHT).floor() as usize;
        let count = self.visible.len();
        let mut jump = false;
        ui.input_mut(|input| {
            let mut key = |k| input.consume_key(egui::Modifiers::NONE, k);
            if key(Key::ArrowDown) {
                self.current = (self.current + 1).min(count.saturating_sub(1));
                self.scroll = true;
            }
            if key(Key::ArrowUp) {
                self.current = self.current.saturating_sub(1);
                self.scroll = true;
            }
            for (action, target) in [
                (Key::Home, 0),
                (Key::End, count.saturating_sub(1)),
                (Key::PageUp, self.current.saturating_sub(page)),
                (
                    Key::PageDown,
                    (self.current + page).min(count.saturating_sub(1)),
                ),
            ] {
                if key(action) {
                    self.current = target;
                    self.scroll = true;
                }
            }
            if key(Key::ArrowLeft) {
                self.column = 0;
            }
            if key(Key::ArrowRight) {
                self.column = 1;
            }
            jump = sides[self.column].target.is_some() && key(Key::Enter);
        });
        self.snap_column();
        header(ui, sides);
        let mut list = egui::ScrollArea::vertical()
            .id_salt(("changes", formulas, self.filter))
            .max_height(space)
            .animated(false)
            .auto_shrink([false, true]);
        if std::mem::take(&mut self.scroll) {
            let offset = (self.current as f32 + 0.5) * HEIGHT - space * 0.5;
            list = list.vertical_scroll_offset(
                offset.clamp(0.0, (count as f32 * HEIGHT - space).max(0.0)),
            );
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            list.show_rows(ui, HEIGHT, count, |ui, range| {
                for i in range {
                    let selected = (i == self.current).then_some(self.column);
                    let row = self.entry(self.visible[i]);
                    if let Some(side) = row.row(ui, sides, selected) {
                        self.current = i;
                        self.column = side;
                        jump = true;
                    }
                }
            });
        });
        dialog::body(
            ui,
            &format!(
                "{} / {count}    {}",
                self.current + 1,
                if sides[0].target.is_some() {
                    tr("点击任一侧定位。↑ ↓ 选差异，← → 选文档，回车打开。")
                } else {
                    tr("只读对比。未提交的输入不参与。↑ ↓ 选差异，按 Esc 返回。")
                }
            ),
        );
        if jump {
            let index = *self.visible.get(self.current)?;
            let column = self.column;
            let cell = self.entry(index).cells[column].as_ref()?;
            Some((sides[column].target?, cell.hit.clone()))
        } else {
            None
        }
    }
}
