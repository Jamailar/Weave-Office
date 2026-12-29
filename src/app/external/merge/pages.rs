//! Page long regions without eliding the middle or laying out a multi-MiB
//! line on every repaint. Offsets are only for display; decisions always
//! use the exact complete region.
use super::*;
use std::ops::Range;

/// Bound the differences in the three versions by their shared prefix and
/// suffix. Count bytes only after matching whole Unicode scalar values.
fn common<I: Iterator<Item = char>>([a, b, c]: [I; 3]) -> usize {
    a.zip(b)
        .zip(c)
        .take_while(|((a, b), c)| a == b && b == c)
        .map(|((a, _), _)| a.len_utf8())
        .sum()
}

pub(super) fn for_region(parts: [&str; 3]) -> [Pages; 3] {
    let start = common(parts.map(str::chars));
    let suffix = common(parts.map(|s| s[start..].chars().rev()));
    std::array::from_fn(|side| {
        let text = parts[side];
        let end = if side != 0 && text == parts[0] {
            start
        } else {
            text.len() - suffix
        };
        Pages::new(text, side, start..end)
    })
}

#[derive(Default)]
pub(super) struct Pages {
    breaks: Vec<usize>,
    index: usize,
    changed: Range<usize>,
    side: usize,
    reveal: bool,
}

impl Pages {
    fn new(text: &str, side: usize, changed: Range<usize>) -> Self {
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
        let index = breaks.partition_point(|&i| i <= changed.start) - 1;
        breaks.push(text.len());
        Self {
            breaks,
            index,
            changed,
            side,
            reveal: true,
        }
    }

    fn label(&self, text: &str) -> (String, Range<usize>) {
        let lo = self.breaks[self.index];
        let hi = self.breaks[self.index + 1];
        let first = self.changed.start.clamp(lo, hi);
        let last = self.changed.end.clamp(lo, hi);
        let visible = |s: &str| s.replace('\n', "↵\n").replace('\t', "⇥");
        let mut label = visible(&text[lo..first]);
        let start = label.len();
        label.push_str(&visible(&text[first..last]));
        let end = label.len();
        label.push_str(&visible(&text[last..hi]));
        (label, start..end)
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
        let dark = ui.visuals().dark_mode;
        let [local, disk] = compare::change_colors(dark);
        let base = if dark {
            Color32::from_rgb(249, 199, 113)
        } else {
            Color32::from_rgb(145, 87, 6)
        };
        let color = [base, local, disk][self.side];
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr(title)).strong().color(color));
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
                let (label, changed) = self.label(text);
                let cursor = egui::text::CCursor::new(label[..changed.start].chars().count());
                let mut job =
                    compare::marked_text(ui, &label, changed, color, egui::FontId::monospace(13.0));
                job.wrap.max_width = ui.available_width().max(1.0);
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt((title, self.index))
                    .min_scrolled_height(22.0)
                    .max_height(height)
                    .auto_shrink([false, false]);
                if std::mem::take(&mut self.reveal) && !text.is_empty() {
                    let y = galley.pos_from_cursor(cursor).center().y;
                    scroll = scroll.vertical_scroll_offset((y - height * 0.35).max(0.0));
                }
                scroll.show(ui, |ui| {
                    if text.is_empty() {
                        ui.weak(tr("此处没有内容"));
                        return;
                    }
                    ui.add(egui::Label::new(galley).selectable(true));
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
        let pages = Pages::new(&text, 0, 0..text.len());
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

#[test]
fn start_on_the_first_changed_page_and_highlight_the_difference_after_rendering_markers() {
    let prefix = "中文📝\t".repeat(1200);
    let text = ["120\t", "130\n", "150🐈"].map(|value| format!("{prefix}{value}元\n"));
    let parts = text.each_ref().map(String::as_str);
    let pages = for_region(parts);
    for i in 0..3 {
        assert!(pages[i].index > 0);
        let (label, range) = pages[i].label(parts[i]);
        assert_eq!(&label[range], ["20⇥", "30↵\n", "50🐈"][i]);
    }
    let [base, local, disk] = for_region(["a\n", "a\n", "a"]);
    assert_eq!(base.changed, 1..2);
    assert!(local.changed.is_empty());
    assert!(disk.changed.is_empty());
}
