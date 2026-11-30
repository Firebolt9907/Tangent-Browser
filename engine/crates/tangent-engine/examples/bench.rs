//! Engine micro-benchmark. Runs on the host or on a device (`cargo ndk ... --example bench`,
//! then `adb push` + run; see engine/README.md). Prints one JSON line per fixture so results are
//! machine-comparable across commits (BENCHMARKS.md).
//!
//! `bench [iterations] [fixture.html ...]` — defaults to engine/fixtures/*.html, 20 iterations.

use std::{env, fs, path::PathBuf, time::Instant};
use tangent_engine::{Page, ViewportSize};

// A typical 1080x2400 phone at density 2.75 (412 CSS px wide).
const VP: (u32, u32, f32) = (1080, 2400, 2.75);

fn median(v: &mut [u128]) -> u128 {
    v.sort_unstable();
    v[v.len() / 2]
}

fn peak_rss_kib() -> Option<u64> {
    let s = fs::read_to_string("/proc/self/status").ok()?;
    s.lines().find(|l| l.starts_with("VmHWM:"))?.split_whitespace().nth(1)?.parse().ok()
}

fn main() {
    let mut args = env::args().skip(1);
    let iters: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    let mut fixtures: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if fixtures.is_empty() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        fixtures = fs::read_dir(dir).unwrap().filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
        fixtures.sort();
    }
    let (w, h, s) = VP;
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for f in fixtures {
        let html = fs::read_to_string(&f).unwrap();
        let (mut parse, mut resolve, mut paint, mut scroll, mut idle) = (vec![], vec![], vec![], vec![], vec![]);
        // Fling-like sequence: 60 consecutive frames scrolling 24 physical px each.
        let (mut fling_median, mut fling_total) = (vec![], vec![]);
        for _ in 0..iters {
            let t = Instant::now();
            let mut p = Page::load_html(&html, None, ViewportSize::new(w, h, s));
            parse.push(t.elapsed().as_micros());
            let st = p.render(&mut buf, (w * 4) as usize).unwrap();
            resolve.push(st.resolve_us as u128);
            paint.push(st.paint_us as u128);
            if p.scroll_by(0.0, 200.0) {
                scroll.push(p.render(&mut buf, (w * 4) as usize).map_or(0, |s| s.paint_us as u128));
            }
            let mut frames = vec![];
            for _ in 0..60 {
                if !p.scroll_by(0.0, 24.0) { break; }
                let t = Instant::now();
                p.render(&mut buf, (w * 4) as usize);
                frames.push(t.elapsed().as_micros());
            }
            fling_total.push(frames.iter().sum::<u128>());
            if !frames.is_empty() { fling_median.push(median(&mut frames)); }
            // Idle frame: must be (near) free — this is the static-page energy contract.
            let t = Instant::now();
            assert!(p.render(&mut buf, (w * 4) as usize).is_none());
            idle.push(t.elapsed().as_nanos());
        }
        println!(
            "{{\"fixture\":\"{}\",\"iters\":{iters},\"viewport\":\"{w}x{h}@{s}\",\"parse_us\":{},\"resolve_us\":{},\"paint_us\":{},\"scroll_paint_us\":{},\"fling_frame_us\":{},\"fling_60_total_us\":{},\"idle_frame_ns\":{},\"peak_rss_kib\":{}}}",
            f.file_name().unwrap().to_string_lossy(),
            median(&mut parse), median(&mut resolve), median(&mut paint),
            if scroll.is_empty() { 0 } else { median(&mut scroll) },
            if fling_median.is_empty() { 0 } else { median(&mut fling_median) },
            median(&mut fling_total), median(&mut idle),
            peak_rss_kib().map_or("null".into(), |v| v.to_string()),
        );
    }
}
