use super::*;
use egui::{Event, OutputCommand};

fn document() -> (TextApp, egui::Context) {
    let text: String = (0..1600)
        .map(|i| format!("{i:06}: The quick brown fox jumps over the lazy dog. 0123456789 ABC\n"))
        .collect();
    assert!(text.len() >= WINDOWED_LAYOUT);
    let mut app = TextApp::from_bytes(Kind::PlainText, "demo.txt", text.as_bytes()).unwrap();
    let ctx = egui::Context::default();
    for _ in 0..3 {
        render(&mut app, &ctx, vec![]);
    }
    (app, ctx)
}

fn render(app: &mut TextApp, ctx: &egui::Context, events: Vec<Event>) {
    let output = frame(app, ctx, 900.0, events);
    let mut visible = 0;
    for shape in &output.shapes {
        let Shape::Text(t) = &shape.shape else {
            continue;
        };
        if t.galley.text() != app.text() {
            continue;
        }
        let clip = shape.clip_rect.translate(-t.pos.to_vec2());
        for (row, source) in t.galley.rows.iter().zip(app.text().lines()) {
            if clip.intersects(row.rect()) {
                assert_eq!(row.text(), source);
                visible += 1;
            }
        }
    }
    assert!(visible > 0);
    output.drop_without_applying_deltas();
}

#[test]
fn scrolling_typing_copying_and_replacing_across_distant_rows_preserve_the_buffer() {
    let (mut app, ctx) = document();
    let initial = app.text().to_owned();
    let row = 1493;
    let at = initial.find("001493:").unwrap() + 4;
    let original_row = initial.lines().nth(row).unwrap();
    let cached = |app: &TextApp| Arc::clone(&app.cache.layout.as_ref().unwrap().galley);
    assert!(cached(&app).rows[row].visuals.mesh.is_empty());
    for _ in 0..3 {
        render(&mut app, &ctx, scroll_to_bottom(pos2(280., 320.)));
    }
    for _ in 0..20 {
        render(&mut app, &ctx, vec![]);
    }
    app.select(Selection::caret(at));
    render(&mut app, &ctx, vec![]);
    assert_eq!(cached(&app).rows[row].text(), original_row);
    render(&mut app, &ctx, vec![Event::Text("中".into())]);
    let mut edited = initial.clone();
    edited.insert(at, '中');
    assert_eq!(app.text(), edited);
    render(&mut app, &ctx, vec![shortcut(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(app.text(), initial);
    render(&mut app, &ctx, vec![shortcut(Key::A, Modifiers::COMMAND)]);
    let copied = frame(&mut app, &ctx, 900.0, vec![Event::Copy]);
    assert!(
        copied
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd, OutputCommand::CopyText(s) if *s == initial))
    );
    copied.drop_without_applying_deltas();
    frame(&mut app, &ctx, 900.0, vec![Event::Text("已替换".into())]).drop_without_applying_deltas();
    assert_eq!(app.text(), "已替换");
    frame(
        &mut app,
        &ctx,
        900.0,
        vec![shortcut(Key::Z, Modifiers::COMMAND)],
    )
    .drop_without_applying_deltas();
    assert_eq!(app.text(), initial);
    assert!(!app.dirty());
}

#[test]
fn enabling_accesskit_rebuilds_every_row_from_original_text() {
    let (mut app, ctx) = document();
    ctx.enable_accesskit();
    let output = frame(&mut app, &ctx, 900.0, vec![]);
    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
    let nodes: std::collections::HashMap<_, _> =
        tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let accessible: String = nodes[&app.text_id().accesskit_id()]
        .children()
        .iter()
        .filter_map(|id| nodes[id].value())
        .collect();
    assert_eq!(accessible.len(), app.text().len());
    assert!(accessible == app.text());
    output.drop_without_applying_deltas();
    let galley = &app.cache.layout.as_ref().unwrap().galley;
    assert!(
        galley
            .rows
            .iter()
            .map(|r| r.text())
            .eq(app.text().split('\n').map(str::to_owned))
    );
    ctx.disable_accesskit();
    render(&mut app, &ctx, vec![]);
    assert!(
        app.cache.layout.as_ref().unwrap().galley.rows[700]
            .visuals
            .mesh
            .is_empty()
    );
}

fn visible_chars(app: &mut TextApp, ctx: &egui::Context, width: f32) -> Range<usize> {
    let output = frame(app, ctx, width, vec![]);
    let layout = app.cache.layout.as_ref().unwrap();
    let range = output
        .shapes
        .iter()
        .find_map(|shape| {
            let Shape::Text(t) = &shape.shape else {
                return None;
            };
            if t.galley.text() != app.text() {
                return None;
            }
            let clip = shape.clip_rect.translate(-t.pos.to_vec2());
            let rows = &layout.galley.rows;
            let start = rows.partition_point(|r| r.max_y() <= clip.top());
            let end = rows.partition_point(|r| r.min_y() < clip.bottom());
            let offset = |i| {
                layout
                    .row_starts
                    .get(i)
                    .copied()
                    .unwrap_or_else(|| app.text().chars().count())
            };
            Some(offset(start)..offset(end))
        })
        .unwrap();
    output.drop_without_applying_deltas();
    range
}

#[test]
fn window_resizing_and_zoom_follow_the_visible_caret() {
    let (mut app, ctx) = document();
    let at = app.text().find("001493:").unwrap() + 14;
    app.select(Selection::caret(at));
    for _ in 0..24 {
        visible_chars(&mut app, &ctx, 900.0);
    }
    for (width, size) in [(900., 13.), (465., 13.), (465., 22.), (910., 13.)] {
        app.font_size = size;
        visible_chars(&mut app, &ctx, width);
        let visible = visible_chars(&mut app, &ctx, width);
        assert!(
            visible.contains(&at),
            "{at} missing from {visible:?} at {width} x {size}"
        );
        assert_eq!(app.selection().head, at);
    }
}

#[test]
fn rewrapping_when_reading_preserves_the_top_row_instead_of_jumping_to_the_caret() {
    let (mut app, ctx) = document();
    render(&mut app, &ctx, scroll_to_bottom(pos2(280., 320.)));
    for _ in 0..24 {
        visible_chars(&mut app, &ctx, 900.0);
    }
    let before = app.cache.anchor.unwrap().character;
    assert!(before > app.text().len() / 2);
    assert_eq!(app.selection().head, 0);
    visible_chars(&mut app, &ctx, 465.0);
    let visible = visible_chars(&mut app, &ctx, 465.0);
    assert!(
        visible.contains(&before),
        "expected {before} in {visible:?}"
    );
    assert_eq!(app.selection().head, 0);
}
