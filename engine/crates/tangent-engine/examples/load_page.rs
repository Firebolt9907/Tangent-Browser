//! Real-page load diagnostic: `load_page <file.html> <base-url> [out.png]`.
//! Mimics the Android host-fetched path and prints how long each stage takes, so a page that
//! "never loads" on a phone can be reproduced on the host. Subresources are failed (an offline
//! broker), unless `TANGENT_NET=1`, which fetches them with curl like the browser's broker
//! (same UA, no cookies). With `out.png`, the final first screen is written there.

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
    let net = env::var("TANGENT_NET").is_ok_and(|v| v == "1");
    // Event loop like the renderer's: deliver responses, run due timers, render; until the page
    // settles (nothing pending and no timer due within 100 ms) or `TANGENT_SETTLE_MS` elapses.
    let settle = env::var("TANGENT_SETTLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(5000u128);
    let t = Instant::now();
    let mut pending = reqs;
    let mut total = 0;
    while t.elapsed().as_millis() < settle && total < 600 {
        for (id, url) in std::mem::take(&mut pending) {
            total += 1;
            let r = if net { fetch(&url) } else { Err("offline".into()) };
            p.deliver_resource(id, r);
        }
        match p.next_timer_ms() {
            Some(ms) if ms <= 100.0 => { std::thread::sleep(std::time::Duration::from_millis(ms as u64)); p.run_timers(); }
            _ => {}
        }
        p.render(&mut buf, (w * 4) as usize); // style resolution discovers more resources
        pending = p.take_resource_requests();
        if pending.is_empty() && p.next_timer_ms().is_none_or(|ms| ms > 100.0) { break; }
    }
    eprintln!("resources: {total} in {} ms (net={net})", t.elapsed().as_millis());
    for (l, m) in p.take_console().into_iter().take(30) { eprintln!("console {l}: {}", m.chars().take(220).collect::<String>()); }
    // Visible text (script/style/noscript/template content excluded), as tools/site-sweep/chrome_ref.js.
    if let Ok(v) = p.eval("(function(){const b=document.body;if(!b)return 0;const L=(e)=>e.textContent.replace(/\\s+/g,' ').trim().length;let n=L(b);for(const e of b.querySelectorAll('script,style,noscript,template'))n-=L(e);return Math.max(n,0)})() + ' text chars, ' + document.querySelectorAll('*').length + ' elements'") {
        eprintln!("content: {v}");
    }
    let t = Instant::now();
    let st = p.render(&mut buf, (w * 4) as usize);
    eprintln!("second frame: {} ms ({:?}); height {}", t.elapsed().as_millis(), st.map(|s| (s.resolve_us, s.paint_us)), p.content_height());
    if let Ok(sel) = env::var("TANGENT_CHAIN") {
        for l in p.debug_chain(&sel) { eprintln!("chain {l}"); }
    }
    if env::var("TANGENT_OVERFLOW").is_ok() {
        for l in p.debug_overflow(env::var("TANGENT_OVERFLOW").ok().and_then(|v| v.parse().ok()).unwrap_or(40)) { eprintln!("overflow {l}"); }
    }
    if let Some(out) = a.get(3) {
        p.invalidate();
        p.render(&mut buf, (w * 4) as usize);
        let f = fs::File::create(out).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&buf).unwrap();
        eprintln!("wrote {out}");
    }
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("curl")
        .args(["-sSfL", "--max-time", "20", "-A", "Mozilla/5.0 (Linux; Android) TangentEngine/0.1 (experimental)", url])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() { Ok(out.stdout) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
}
