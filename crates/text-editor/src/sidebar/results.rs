//! Search and backlink results share one scrollable list. A heading and
//! every matching line take one slot, so only visible rows need layout.

use super::FileHits;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use std::ops::Range;
use std::path::{Path, PathBuf};

pub(super) fn show(
    ui: &mut Ui,
    files: &[FileHits],
    root: Option<&Path>,
) -> Option<(PathBuf, usize)> {
    let total = files.iter().map(|f| f.lines.len() + 1).sum::<usize>();
    if total == 0 {
        return None;
    }
    let font = FontId::proportional(12.5);
    let height = (ui.fonts_mut(|f| f.row_height(&font)).ceil() * 2.0 + 4.).max(34.);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, height, total, |ui, visible| {
            let mut start = 0;
            let mut chosen = None;
            for file in files {
                let end = start + file.lines.len() + 1;
                if start >= visible.end {
                    break;
                }
                if visible.contains(&start) {
                    heading(ui, file, root, height);
                }
                if visible.start < end {
                    let lines = start + 1;
                    let from = visible.start.saturating_sub(lines);
                    let to = end.min(visible.end) - lines;
                    for (line, text, hit) in &file.lines[from..to] {
                        if result(ui, height, &font, *line, text, hit.clone()) {
                            chosen = Some((file.path.clone(), *line));
                        }
                    }
                }
                start = end;
            }
            chosen
        })
        .inner
}

fn heading(ui: &mut Ui, file: &FileHits, root: Option<&Path>, height: f32) {
    let name = root
        .and_then(|root| file.path.strip_prefix(root).ok())
        .unwrap_or(&file.path)
        .to_string_lossy();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 3, ui.visuals().faint_bg_color);
    let count = painter.text(
        pos2(rect.right() - 5., rect.center().y),
        Align2::RIGHT_CENTER,
        file.lines.len().to_string(),
        FontId::proportional(12.0),
        ui.visuals().weak_text_color(),
    );
    let width = (count.left() - rect.left() - 10.).max(1.);
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &name,
        0.,
        egui::TextFormat::simple(FontId::proportional(13.), ui.visuals().strong_text_color()),
    );
    paint(ui, rect, 5., width, job);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, &name));
    response.on_hover_text(file.path.to_string_lossy());
}

fn result(
    ui: &mut Ui,
    height: f32,
    font: &FontId,
    line: usize,
    text: &str,
    hit: Range<usize>,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let line = (line + 1).to_string();
    let painter = ui.painter().with_clip_rect(rect);
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 3, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let number = painter.text(
        pos2(rect.left() + 3., rect.center().y),
        Align2::LEFT_CENTER,
        &line,
        FontId::monospace(11.5),
        ui.visuals().weak_text_color(),
    );
    let offset = (number.width() + 11.).max(28.);
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
    let mut found = plain.clone();
    found.background = Color32::from_rgba_unmultiplied(250, 200, 40, 110);
    job.append(&text[..hit.start], 0., plain.clone());
    job.append(&text[hit.clone()], 0., found);
    job.append(&text[hit.end..], 0., plain);
    paint(ui, rect, offset, (rect.width() - offset - 3.).max(1.), job);
    response
        .widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, format!("{line}  {text}")));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{line}  {text}"))
        .clicked()
}

fn paint(ui: &Ui, rect: Rect, offset: f32, width: f32, mut job: egui::text::LayoutJob) {
    job.wrap.max_rows = 2;
    job.wrap.max_width = width;
    job.wrap.break_anywhere = true;
    let row = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let pos = pos2(rect.left() + offset, rect.center().y - row.size().y / 2.);
    ui.painter()
        .with_clip_rect(rect)
        .galley(pos, row, ui.visuals().text_color());
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, Pos2, RawInput, Shape};

    #[test]
    fn virtual_list_reaches_and_opens_the_last_result_across_file_boundaries() {
        let files: Vec<_> = [("alpha.txt", 1998), ("group/beta.md", 2)]
            .into_iter()
            .map(|(name, count)| FileHits {
                path: name.into(),
                lines: (0..count)
                    .map(|i| (i, format!("猫 {name} {i}"), 0..3))
                    .collect(),
            })
            .collect();
        let ctx = egui::Context::default();
        let draw = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(250., 380.))),
                focused: true,
                events,
                ..Default::default()
            };
            let mut chosen = None;
            let output = ctx.run_ui(input, |ui| {
                chosen = show(ui, &files, None);
            });
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.job.text.starts_with('猫') => {
                        Some((t.galley.job.text.clone(), t.pos + vec2(5., 6.)))
                    }
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            assert!(labels.len() < 20);
            (labels, chosen)
        };
        let (first, _) = draw(vec![]);
        assert_eq!(first[0].0, "猫 alpha.txt 0");
        draw(vec![
            Event::PointerMoved(pos2(100., 200.)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., -1_000_000.),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ]);
        let (last, _) = draw(vec![]);
        let (_, pos) = last
            .iter()
            .find(|(label, _)| label == "猫 group/beta.md 1")
            .expect("last file and matching line visible at bottom");
        let click = |pressed| {
            draw(vec![
                Event::PointerMoved(*pos),
                Event::PointerButton {
                    pos: *pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ])
            .1
        };
        assert_eq!(click(true), None);
        assert_eq!(click(false), Some((PathBuf::from("group/beta.md"), 1)));
    }
}
