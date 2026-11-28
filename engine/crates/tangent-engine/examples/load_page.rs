//! Real-page load diagnostic: `load_page <file.html> <base-url> [resource-dir]`.
//! Mimics the Android host-fetched path and prints how long each stage takes, so a page that
//! "never loads" on a phone can be reproduced on the host. Subresources are answered from
//! `resource-dir/<index>` if present, otherwise failed (like an offline broker).

use std::{env, fs, time::Instant};
use tangent_engine::{Page, ViewportSize};

fn main() {
    let a: Vec<String> = env::args().collect();
    let html = fs::read_to_string(&a[1]).unwrap();
    let base = a.get(2).map(String::as_str);
    let (w, h, s) = (1080u32, 2400u32, 2.75f32);
    let t = Instant::now();
    let mut p = Page::load_html_host_fetched(&html, base, ViewportSize::new(w, h, s));
    eprintln!("create (parse + inline script): {} ms", t.elapsed().as_millis());
    let reqs = p.take_resource_requests();
    eprintln!("resource requests: {}", reqs.len());
    for (_, u) in reqs.iter().take(10) { eprintln!("  {u}"); }
    for (l, m) in p.take_console().into_iter().take(20) { eprintln!("console {l}: {}", m.chars().take(200).collect::<String>()); }
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let t = Instant::now();
    let st = p.render(&mut buf, (w * 4) as usize);
    eprintln!("first frame: {} ms ({:?})", t.elapsed().as_millis(), st.map(|s| (s.resolve_us, s.paint_us)));
    let t = Instant::now();
    for (id, _) in reqs { p.deliver_resource(id, Err("offline".into())); }
    eprintln!("fail all resources: {} ms; new requests {}", t.elapsed().as_millis(), p.take_resource_requests().len());
    let t = Instant::now();
    let st = p.render(&mut buf, (w * 4) as usize);
    eprintln!("second frame: {} ms ({:?}); height {}", t.elapsed().as_millis(), st.map(|s| (s.resolve_us, s.paint_us)), p.content_height());
}
