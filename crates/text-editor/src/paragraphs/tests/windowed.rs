use super::*;
use crate::syntax::{Language, highlight};
use std::fmt::Write;

fn sample() -> String {
    let mut text = String::new();
    for index in 0..300 {
        match index % 41 {
            4 => text.push_str("/* open\n"),
            7 => text.push_str("end */\n"),
            12 => text.push_str("中文区分大小写 \t e\u{301} 📝\n"),
            11 => writeln!(text, "工单 {index:06}\t地区 杭州 | 数量 123").unwrap(),
            13 => text.push_str("العربية\n"),
            14 => text.push_str("1234 + ...\n"),
            15 => text.push('\n'),
            21 => text.push_str("\tlet x = \"wide\";\n"),
            27 => writeln!(text, "{}", "ABC xyz ".repeat(41)).unwrap(),
            31 => text.push_str("   \n"),
            32 => text.push_str("let x = 'A'; // 1234 !. ,<>  \n"),
            _ => writeln!(text, "let item_{index:06} = foo(x);").unwrap(),
        }
    }
    text
}

#[test]
fn scrolling_matches_full_geometry_and_paints_exact_visible_glyphs() {
    let text = sample();
    let mut tokens = vec![];
    highlight(Language::for_path("test.rs"), &text, 0, &mut tokens);
    tokens.sort_by_key(|(r, _)| r.start);

    for scale in [1., 1.25, 1.75, 2.] {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        ctx.run_ui(Default::default(), |ui| {
            let mut cache = Paragraphs::default();
            let mut highlighting = Highlighting::default();
            highlighting.reset(Language::for_path("test.rs"), &text, None);
            for width in [f32::INFINITY, 255.75, 153.2] {
                let style = Style {
                    palette: Palette::new(false, Color32::BLACK),
                    size: 14.0,
                    mono: FontFamily::Monospace,
                    bold: FontFamily::Proportional,
                    proportional: FontFamily::Proportional,
                    wrap_width: width,
                };
                let real = layout::code_job(&text, &tokens, &style);
                let expected = Paragraphs::default().layout(ui, real, None);
                let caret = text.find("item_000200").unwrap();
                let cc = CCursor::new(text[..caret].chars().count());
                let caret_rect = expected.pos_from_cursor(cc);
                for top in [0.0, 1712.0, expected.rect.bottom() - 400., 0.0] {
                    let view = Viewport::at(top, caret);
                    let job = layout::code_job(&text, &[], &style);
                    let actual = cache.layout(
                        ui,
                        job,
                        Some(Code {
                            view,
                            tokens: &mut highlighting,
                            style: &style,
                        }),
                    );
                    assert!(cache.covers(Some(view)));
                    assert!(!cache.covers(None));
                    assert_eq!(actual.text(), text);
                    assert_eq!(actual.rect, expected.rect);
                    assert_eq!(actual.rows.len(), expected.rows.len());
                    let mut skipped = 0;
                    for (i, (a, e)) in actual.rows.iter().zip(&expected.rows).enumerate() {
                        assert_eq!(a.rect(), e.rect(), "row {i}, scale {scale}, width {width}");
                        assert_eq!(a.ends_with_newline, e.ends_with_newline);
                        assert_eq!(a.rtl_paragraph, e.rtl_paragraph);
                        assert_eq!(a.glyphs.len(), e.glyphs.len());
                        for (g, original) in a.glyphs.iter().zip(&e.glyphs) {
                            assert_eq!(
                                g.pos, original.pos,
                                "row {i}, scale {scale}, width {width}"
                            );
                            assert_eq!(g.advance_width, original.advance_width);
                        }
                        if a.visuals.mesh.is_empty() && !e.visuals.mesh.is_empty() {
                            skipped += 1;
                            assert!(a.max_y() < top || a.min_y() > top + 460.);
                            assert!(!a.rect().intersects(caret_rect.shrink(0.1)));
                            let folded = e.text().replace(|c: char| c.is_ascii_digit(), "0");
                            assert!(a.text().trim().is_empty() || a.text() == folded);
                        } else {
                            assert_eq!(a.text(), e.text());
                            assert!(a.visuals == e.visuals, "changed paint in row {i}");
                        }
                    }
                    if width.is_infinite() {
                        assert!(skipped > 100);
                    }
                    assert_eq!(actual.pos_from_cursor(cc), caret_rect);
                    for index in (0..text.chars().count()).step_by(137) {
                        let cursor = CCursor::new(index);
                        let p = expected.pos_from_cursor(cursor);
                        assert_eq!(actual.pos_from_cursor(cursor), p);
                        assert_eq!(
                            actual.cursor_from_pos(p.center().to_vec2()),
                            expected.cursor_from_pos(p.center().to_vec2())
                        );
                    }
                }
            }
        })
        .drop_without_applying_deltas();
    }
}
