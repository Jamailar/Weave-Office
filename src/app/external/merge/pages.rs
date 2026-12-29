//! Page long regions without eliding the middle or laying out a multi-MiB
//! line on every repaint. Offsets are only for display; decisions always
//! use the exact complete region.
use super::*;

#[derive(Default)]
pub(super) struct Pages {
    breaks: Vec<usize>,
    index: usize,
}

impl Pages {
    pub(super) fn new(text: &str) -> Self {
        let mut breaks = vec![0];
        let (mut line_count, mut start) = (0, 0);
        for (i, c) in text.char_indices() {
            if i - start >= 4096 || line_count == 48 {
                breaks.push(i);
                start = i;
                line_count = 0;
            }
            line_count += usize::from(c == '\n');
        }
        breaks.push(text.len());
        Self { breaks, index: 0 }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        text: &str,
        lines: &std::ops::Range<usize>,
        height: f32,
    ) {
        let count = self.breaks.len() - 1;
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr(title));
            if !lines.is_empty() {
                let number = if lines.len() == 1 {
                    (lines.start + 1).to_string()
                } else {
                    format!("{}–{}", lines.start + 1, lines.end)
                };
                ui.weak(tr("第 {n} 行").replace("{n}", &number));
            }
            if count > 1 {
                if ui
                    .add_enabled(self.index > 0, egui::Button::new("‹"))
                    .on_hover_text(tr("上页"))
                    .clicked()
                {
                    self.index -= 1;
                }
                ui.label(format!("{} / {count}", self.index + 1));
                if ui
                    .add_enabled(self.index + 1 < count, egui::Button::new("›"))
                    .on_hover_text(tr("下页"))
                    .clicked()
                {
                    self.index += 1;
                }
            }
        });
        egui::Frame::NONE
            .fill(ui.visuals().faint_bg_color)
            .corner_radius(4)
            .inner_margin(7)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt((title, self.index))
                    .min_scrolled_height(22.0)
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if text.is_empty() {
                            ui.weak(tr("此处没有内容"));
                            return;
                        }
                        let part = &text[self.breaks[self.index]..self.breaks[self.index + 1]];
                        let label = part.replace('\n', "↵\n").replace('\t', "⇥");
                        ui.add(
                            egui::Label::new(RichText::new(label).monospace())
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
    }
}

#[test]
fn long_regions_are_available_in_full_including_multibyte_page_boundaries() {
    for text in [
        String::new(),
        "🐱中文Привет".repeat(6000),
        "行\n".repeat(8_945),
    ] {
        let pages = Pages::new(&text);
        let mut collected = String::new();
        for offsets in pages.breaks.windows(2) {
            let part = &text[offsets[0]..offsets[1]];
            assert!(part.len() <= 4099);
            assert!(part.matches('\n').count() <= 48);
            collected.push_str(part);
        }
        assert_eq!(collected, text);
    }
}
