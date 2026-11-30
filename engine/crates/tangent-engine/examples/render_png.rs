//! `cargo run --release --example render_png -- in.html out.png [width height scale]`
//! Renders a local HTML file through the Tangent engine (no browser involved) and prints timing.

use std::{env, fs, io::BufWriter};
use tangent_engine::{Page, ViewportSize};

fn main() {
    let a: Vec<String> = env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: render_png <in.html> <out.png> [width] [height] [scale]");
        std::process::exit(2);
    }
    let html = fs::read_to_string(&a[1]).expect("read html");
    let w: u32 = a.get(3).map_or(1080, |s| s.parse().unwrap());
    let h: u32 = a.get(4).map_or(2400, |s| s.parse().unwrap());
    let scale: f32 = a.get(5).map_or(2.75, |s| s.parse().unwrap());
    let base = format!("file://{}", fs::canonicalize(&a[1]).unwrap().display());

    let t = std::time::Instant::now();
    let mut page = Page::load_html(&html, Some(&base), ViewportSize::new(w, h, scale));
    let parse_us = t.elapsed().as_micros();
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let stats = page.render(&mut buf, (w * 4) as usize).unwrap();
    // A second frame after a scroll exercises the paint-only path.
    page.scroll_by(0.0, 300.0);
    let scrolled = page.render(&mut buf, (w * 4) as usize);
    println!(
        "title={:?} parse={}us first_frame: resolve={}us paint={}us | scroll_frame: {:?}",
        page.title(), parse_us, stats.resolve_us, stats.paint_us, scrolled
    );
    page.scroll_by(0.0, -300.0);
    page.render(&mut buf, (w * 4) as usize);

    let f = fs::File::create(&a[2]).expect("create png");
    let mut enc = png::Encoder::new(BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&buf).unwrap();
}
