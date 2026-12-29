//! Reproducible CPU-only literal search workloads for the public range API.
//! Run with cargo run --release --locked -p weave-text-editor --example search_perf.
use std::hint::black_box;
mod timing;
use timing::median;
use weave_text_editor::edit::find_all;

fn measure(name: &str, unit: &str, copies: usize, query: &str, whole: bool, per_unit: usize) {
    let text = unit.repeat(copies);
    let expected = per_unit * copies;
    assert!(expected <= 100_000);
    median(name, || {
        let hits = find_all(black_box(&text), black_box(query), false, whole);
        assert_eq!(black_box(hits).len(), expected);
    });
}

fn main() {
    let report = "项目 No. 12, Straße, 周报\n";
    measure("mixed / missing Latin", report, 32_000, "Hello", false, 0);
    measure("mixed / missing CJK", report, 32_000, "结算单", false, 0);
    measure("mixed / CJK hit", report, 32_000, "项目", false, 1);
    measure("mixed / word boundary", report, 32_000, "straße", true, 1);
    measure(
        "mixed / expanded case",
        "İi KK k i\u{307} ẞß\n",
        32_000,
        "i\u{307}",
        false,
        2,
    );
    measure("ASCII / common letter", "a", 100_000, "A", false, 1);
    measure(
        "ASCII / short repeated prefix",
        "a",
        524_288,
        "aaaaaaaab",
        false,
        0,
    );
    measure(
        "ASCII / long repeated prefix",
        "a",
        524_288,
        &format!("{}b", "a".repeat(64)),
        false,
        0,
    );
    measure(
        "ASCII / rare match",
        &format!("{}Needle\n", "x".repeat(4096)),
        256,
        "needle",
        false,
        1,
    );
    measure(
        "ASCII / whole word rejected",
        "example_id = 2026;\n",
        32_000,
        "example",
        true,
        0,
    );
}
