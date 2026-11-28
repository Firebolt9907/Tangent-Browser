//! JavaScript end to end: script mutates the DOM, the engine re-styles, re-lays-out and repaints.
#![cfg(feature = "js")]

use tangent_engine::{Page, TapResult, ViewportSize};

const W: u32 = 100;
const H: u32 = 100;

fn px(buf: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

fn page(html: &str) -> Page {
    Page::load_html(html, Some("https://example.test/"), ViewportSize::new(W, H, 1.0))
}

#[test]
fn inline_script_changes_what_is_painted() {
    let mut p = page(r#"<html><body style="margin:0"><div id=box style="width:100px;height:100px;background:#00f"></div>
        <script>document.getElementById('box').style.background = 'rgb(255, 0, 0)';</script></body></html>"#);
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 50, 50), [255, 0, 0]);
    assert!(p.take_console().is_empty());
}

#[test]
fn script_created_elements_are_laid_out() {
    let mut p = page(r#"<html><body style="margin:0"><script>
        for (const c of ['#f00', '#0f0']) {
          const d = document.createElement('div');
          d.style.cssText = 'height: 50px; background: ' + c;
          document.body.appendChild(d);
        }</script></body></html>"#);
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 10, 25), [255, 0, 0]);
    assert_eq!(px(&buf, 10, 75), [0, 255, 0]);
}

#[test]
fn tap_runs_click_handlers_and_repaints() {
    let mut p = page(r#"<html><head><style>button { background: #f00 } button.on { background: #0f0 }</style></head>
        <body style="margin:0"><button id=b style="display:block;width:100px;height:100px;border:0"></button>
        <script>document.getElementById('b').addEventListener('click', e => e.currentTarget.classList.toggle('on'))</script></body></html>"#);
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 50, 50), [255, 0, 0]);
    assert!(!p.needs_frame());
    assert_eq!(p.tap(50.0, 50.0), TapResult::None);
    assert!(p.needs_frame(), "DOM mutation from a handler must schedule a frame");
    let mut buf = vec![0u8; (W * H * 4) as usize];
    p.render(&mut buf, (W * 4) as usize).unwrap();
    assert_eq!(px(&buf, 50, 50), [0, 255, 0]);
}

#[test]
fn prevent_default_suppresses_link_navigation() {
    let html = |prevent: bool| format!(r#"<html><body style="margin:0"><a id=a href="next.html" style="display:block;height:100px">x</a>
        <script>document.getElementById('a').onclick = e => {{ window.clicked = true; {} }}</script></body></html>"#,
        if prevent { "e.preventDefault();" } else { "" });
    let mut p = page(&html(true));
    assert_eq!(p.tap(10.0, 10.0), TapResult::None);
    assert_eq!(p.eval("String(window.clicked)").unwrap(), "true");
    let mut p = page(&html(false));
    assert_eq!(p.tap(10.0, 10.0), TapResult::Link { href: "https://example.test/next.html".into() });
}

#[test]
fn timers_drive_repaints_through_the_host() {
    let mut p = page(r#"<html><body style="margin:0"><div id=d style="height:100px;background:#f00"></div>
        <script>setTimeout(() => document.getElementById('d').style.background = '#00f', 5)</script></body></html>"#);
    p.render_to_vec();
    let due = p.next_timer_ms().expect("a timer is pending");
    assert!(due <= 5.0);
    std::thread::sleep(std::time::Duration::from_millis(6));
    p.run_timers();
    assert!(p.needs_frame());
    let mut buf = vec![0u8; (W * H * 4) as usize];
    p.render(&mut buf, (W * 4) as usize).unwrap();
    assert_eq!(px(&buf, 50, 50), [0, 0, 255]);
    assert_eq!(p.next_timer_ms(), None, "no timers left: host schedules nothing");
}

#[test]
fn static_pages_do_not_start_a_script_runtime() {
    let mut p = page("<html><body><p>no scripts</p></body></html>");
    p.render_to_vec();
    assert_eq!(p.next_timer_ms(), None);
    assert!(!p.has_script_runtime());
}

#[test]
fn script_errors_reach_the_host_console() {
    let mut p = page("<html><body><script>console.warn('careful'); undefinedFn();</script></body></html>");
    let c = p.take_console();
    assert_eq!(c[0], ("warn".into(), "careful".into()));
    assert!(c[1].0 == "error" && c[1].1.contains("ReferenceError"), "{c:?}");
}
