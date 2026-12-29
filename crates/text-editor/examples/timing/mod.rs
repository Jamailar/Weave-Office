use std::time::{Duration, Instant};

pub(super) fn median(name: &str, mut run: impl FnMut()) {
    // Warm up fonts, layouts, and the allocator. Batch quick operations to keep
    // clock precision from dominating the results.
    for _ in 0..4 {
        run();
    }
    let mut samples = [0.0; 9];
    for sample in &mut samples {
        let mut n = 0;
        let start = Instant::now();
        loop {
            for _ in 0..(n + 1) {
                run();
            }
            n = 2 * n + 1;
            if start.elapsed() >= Duration::from_millis(15) {
                break;
            }
        }
        *sample = start.elapsed().as_secs_f64() * 1e6 / f64::from(n);
    }
    samples.sort_by(f64::total_cmp);
    println!("{name:38} {:>11.3} us", samples[samples.len() / 2]);
}
