//! Measure one large document per process so peak RSS stays specific to
//! that workload. Run paired builds with scripts/bench-large-text.py.
use egui::{Context, Event, Key, Modifiers, OutputCommand, Pos2, RawInput, Rect, vec2};
use serde_json::json;
use std::fmt::Write;
use std::time::Instant;
use weave_text_editor::{Kind, TextApp, edit::Selection};

fn frame(app: &mut TextApp, ctx: &Context, width: f32, time: f64, events: Vec<Event>) -> f64 {
    let copying = events.contains(&Event::Copy);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 760.))),
        focused: true,
        events,
        time: Some(time),
        ..Default::default()
    };
    let start = Instant::now();
    let mut output = ctx.run_ui(input, |ui| app.hosted_ui(ui));
    let shapes = std::mem::take(&mut output.shapes);
    let meshes = ctx.tessellate(shapes, output.pixels_per_point);
    let ms = start.elapsed().as_secs_f64() * 1e3;
    assert!(!meshes.is_empty());
    if copying {
        assert!(
            output
                .platform_output
                .commands
                .iter()
                .any(|cmd| matches!(cmd, OutputCommand::CopyText(s) if s == app.text()))
        );
    }
    output.drop_without_applying_deltas();
    ms
}

fn command(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }
}

fn peak_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn main() {
    let case = std::env::args().nth(1).expect("pass a workload name");
    let (name, lines, width) = match case.as_str() {
        "source" => ("app.rs", 24_000, 1080.),
        "plain" => ("notes.txt", 24_000, 1080.),
        "orders" => ("orders.txt", 24_000, 1080.),
        "wrapped" => ("orders.txt", 24_000, 475.),
        "repeated" => ("repeated.txt", 24_000, 1080.),
        "markdown" => ("tasks.md", 12_000, 1080.),
        _ => panic!("choose source, plain, orders, wrapped, repeated or markdown"),
    };
    let mut input = String::new();
    for i in 0..lines {
        match name {
            "app.rs" => writeln!(
                input,
                "let n_{i:07}: usize = exports.items.iter().filter(|r| r.active).count();"
            ),
            "notes.txt" => writeln!(
                input,
                "{i:07} Lorem ipsum dolor sit amet, consectetur adipiscing elit incipit."
            ),
            "orders.txt" => writeln!(
                input,
                "工单 {i:07} | 采购 | 税额 12.33 EUR | 城市 杭州 | 交付日期 2026-12-30"
            ),
            "repeated.txt" => writeln!(
                input,
                "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod"
            ),
            "tasks.md" => writeln!(
                input,
                "- [ ] **#{i:07}** Review full contents and return the latest version."
            ),
            _ => unreachable!(),
        }
        .unwrap();
    }
    let kind = if name.ends_with(".md") {
        Kind::Markdown
    } else {
        Kind::PlainText
    };
    let start = Instant::now();
    let mut app = TextApp::from_bytes(kind, name, input.as_bytes()).unwrap();
    let load = start.elapsed().as_secs_f64() * 1e3;
    let ctx = Context::default();
    let draw = |app: &mut TextApp, time, events| frame(app, &ctx, width, time, events);
    let first = draw(&mut app, 0., vec![]);
    let second = draw(&mut app, 0.1, vec![]);
    let mut idle: [f64; 7] = std::array::from_fn(|i| draw(&mut app, 0.2 + 0.1 * i as f64, vec![]));
    idle.sort_by(f64::total_cmp);

    let line = lines * 9 / 10;
    let at = input.match_indices('\n').nth(line - 1).unwrap().0 + 1;
    let start = Instant::now();
    app.select(Selection::caret(at));
    draw(&mut app, 2., vec![]);
    draw(&mut app, 2.1, vec![]);
    let jump = start.elapsed().as_secs_f64() * 1e3;
    assert_eq!(app.selection(), Selection::caret(at));
    let typing = draw(&mut app, 3., vec![Event::Text("中".into())]);
    let mut edited = input.clone();
    edited.insert(at, '中');
    assert!(app.text() == edited && app.dirty());
    let settle = draw(&mut app, 3.1, vec![]);
    let undo = draw(&mut app, 4., vec![command(Key::Z)]);
    assert!(app.text() == input && !app.dirty());
    let editing_peak = peak_kib();
    let select = draw(&mut app, 5., vec![command(Key::A)]);
    assert_eq!(app.selection().range(), 0..input.len());
    let copy = draw(&mut app, 5.1, vec![Event::Copy]);
    assert!(app.text() == input && !app.dirty());

    println!(
        "{}",
        json!({
            "case": case, "lines": lines, "width": width, "bytes": input.len(),
            "load_ms": load, "first_ms": first, "second_ms": second, "idle_ms": idle[3],
            "jump_ms": jump, "type_ms": typing, "settle_ms": settle, "undo_ms": undo,
            "edit_peak_kib": editing_peak, "select_ms": select, "copy_ms": copy,
            "final_peak_kib": peak_kib()
        })
    );
}
