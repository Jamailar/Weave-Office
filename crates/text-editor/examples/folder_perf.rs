//! Pair the same folder-search workloads across releases with
//! scripts/bench-editor.py --mode folder. Source files live in a private vault.
mod timing;

use egui::{
    Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect, Shape,
    TouchPhase, pos2, vec2,
};
use serde_json::json;
use std::{
    fmt::Write,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use weave_text_editor::{Kind, TextApp, sidebar};

fn results(path: &Path) {
    let mut app = TextApp::open(Kind::Markdown, path).unwrap();
    app.set_language_code("en");
    app.command("edit.searchFolder", json!({"query":"needle"}))
        .unwrap();
    let ctx = Context::default();
    let mut frames = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    while frames.len() < 37 {
        assert!(
            Instant::now() < deadline,
            "no folder search result rendered"
        );
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
            focused: true,
            ..Default::default()
        };
        if frames.len() >= 6 {
            input.events.push(Event::PointerMoved(pos2(165., 420.)));
            input.events.push(Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -32.),
                modifiers: Modifiers::NONE,
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
            });
        }
        let start = Instant::now();
        let mut output = ctx.run_ui(input, |ui| app.hosted_ui(ui));
        let shapes = std::mem::take(&mut output.shapes);
        let ready = shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.job.text.contains("Ticket")));
        let meshes = ctx.tessellate(shapes, output.pixels_per_point);
        let us = start.elapsed().as_secs_f64() * 1e6;
        assert!(!meshes.is_empty());
        output.drop_without_applying_deltas();
        if ready {
            frames.push(us);
        } else {
            assert!(frames.is_empty());
            std::thread::yield_now();
        }
    }
    assert!(!app.dirty());
    println!("results / first frame   {:.3} us", frames[0]);
    let scrolling = &mut frames[6..];
    scrolling.sort_by(f64::total_cmp);
    println!(
        "results / scroll   {:.3} us",
        scrolling[scrolling.len() / 2]
    );
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join(".obsidian")).unwrap();
    let current = dir.path().join("notes.md");
    let target = dir.path().join("target.txt");
    let mut tickets = String::new();
    for i in 0..2_001 {
        writeln!(
            tickets,
            "Ticket {i:04} the needle matched at position {i} 中文内容第二页 hello world"
        )
        .unwrap();
    }
    fs::write(&target, &tickets).unwrap();
    fs::write(&current, "# Notes\n").unwrap();
    results(&current);
    let files = [target];
    let mixed = "abcd 00112 status changed 投递成功。\n".repeat(98_000);
    let sparse = mixed.replacen("changed", "needle", 1) + "最后一行 Needle\n";
    for (label, text, query, expected) in [
        ("folder / missing Latin", &mixed, "missing", 0),
        ("folder / missing CJK", &mixed, "延误", 0),
        ("folder / two hits", &sparse, "needle", 2),
        ("folder / 2000 rows", &tickets, "needle", 2_000),
    ] {
        timing::median(label, || {
            let hits = sidebar::search(&files, query, false, Some((&files[0], text)));
            assert_eq!(hits.total, expected);
            assert_eq!(hits.truncated, expected == 2_000);
            if expected == 2 {
                let rows = &hits.files[0].lines;
                assert_eq!((rows[0].0, rows[1].0), (0, 98_000));
                assert_eq!(&rows[1].1[rows[1].2.clone()], "Needle");
            }
        });
    }
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), tickets);
    assert_eq!(fs::read_to_string(&current).unwrap(), "# Notes\n");
}
