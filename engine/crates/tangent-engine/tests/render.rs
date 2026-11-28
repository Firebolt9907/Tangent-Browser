//! End-to-end tests: HTML in → pixels out, with no GeckoView/WebView involved.

use tangent_engine::{Page, TapResult, ViewportSize};

const W: u32 = 200;
const H: u32 = 300;

fn px(buf: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

fn page(html: &str) -> Page {
    Page::load_html(html, Some("https://example.test/dir/"), ViewportSize::new(W, H, 1.0))
}

const BOXES: &str = r#"<!doctype html><html><head><title> Box test </title><style>
  html, body { margin: 0; background: rgb(0, 0, 255); }
  #red { width: 50px; height: 40px; background: #ff0000; margin-left: 10px; }
  #green { width: 100px; height: 1000px; background: rgb(0, 255, 0); }
</style></head><body><div id="red"></div><div id="green"></div></body></html>"#;

#[test]
fn paints_backgrounds_and_block_boxes_at_laid_out_positions() {
    let mut p = page(BOXES);
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 30, 20), [255, 0, 0, 255], "inside #red (10..60, 0..40)");
    assert_eq!(px(&buf, 5, 20), [0, 0, 255, 255], "left margin shows body background");
    assert_eq!(px(&buf, 50, 100), [0, 255, 0, 255], "inside #green below #red");
    assert_eq!(px(&buf, 150, 100), [0, 0, 255, 255], "right of #green");
}

#[test]
fn title_and_content_height() {
    let mut p = page(BOXES);
    assert_eq!(p.title().as_deref(), Some("Box test"));
    assert!((p.content_height() - 1040.0).abs() < 1.0, "got {}", p.content_height());
}

#[test]
fn idle_when_nothing_changed() {
    let mut p = page(BOXES);
    let mut buf = vec![0u8; (W * H * 4) as usize];
    assert!(p.needs_frame());
    assert!(p.render(&mut buf, (W * 4) as usize).is_some());
    assert!(!p.needs_frame(), "static page must not request frames");
    assert!(p.render(&mut buf, (W * 4) as usize).is_none(), "no work without damage");
}

#[test]
fn scroll_moves_content_and_clamps_at_edges() {
    let mut p = page(BOXES);
    p.render_to_vec();
    assert!(!p.scroll_by(0.0, -50.0), "cannot scroll above the top");
    assert!(!p.needs_frame());
    assert!(p.scroll_by(0.0, 30.0));
    assert!(p.needs_frame());
    let buf = p.render_to_vec();
    // #red now spans y in -30..10, so y=5 is still red but y=20 is green.
    assert_eq!(px(&buf, 30, 5), [255, 0, 0, 255]);
    assert_eq!(px(&buf, 30, 20), [0, 255, 0, 255]);
    assert_eq!(p.scroll_offset(), (0.0, 30.0));
    // Scrolling far past the end clamps to content_height - viewport.
    p.scroll_by(0.0, 1.0e6);
    let max = p.content_height() as f64 - H as f64;
    assert!((p.scroll_offset().1 - max).abs() < 1.0, "{:?} vs {max}", p.scroll_offset());
}

#[test]
fn device_scale_maps_css_px_to_physical_px() {
    let mut p = Page::load_html(BOXES, None, ViewportSize::new(400, 600, 2.0));
    let buf = p.render_to_vec();
    let at = |x: u32, y: u32| { let i = ((y * 400 + x) * 4) as usize; [buf[i], buf[i+1], buf[i+2]] };
    assert_eq!(at(60, 40), [255, 0, 0], "CSS (30,20) → physical (60,40)");
    assert_eq!(at(130, 40), [0, 0, 255], "CSS (65,20) is past #red's right edge");
    // Physical-pixel scroll deltas convert to CSS pixels.
    p.scroll_by(0.0, 20.0);
    assert_eq!(p.scroll_offset(), (0.0, 10.0));
}

#[test]
fn text_is_shaped_and_drawn() {
    let mut p = page(r#"<html><body style="margin:0;background:#fff;color:#000;font-size:32px">
        <p style="margin:0">Hello Tangent</p></body></html>"#);
    let buf = p.render_to_vec();
    let dark = (0..40).flat_map(|y| (0..W).map(move |x| (x, y)))
        .filter(|&(x, y)| px(&buf, x, y)[0] < 128).count();
    assert!(dark > 100, "expected glyph pixels in the first line, found {dark}");
    let below = (100..H).flat_map(|y| (0..W).map(move |x| (x, y)))
        .filter(|&(x, y)| px(&buf, x, y)[0] < 128).count();
    assert_eq!(below, 0, "nothing should be drawn below the text");
}

#[test]
fn tap_resolves_links_against_base_url() {
    let mut p = page(r#"<html><body style="margin:0">
        <a href="next.html" style="display:block;height:50px">go</a>
        <div style="height:50px">plain</div></body></html>"#);
    assert_eq!(p.tap(10.0, 20.0), TapResult::Link { href: "https://example.test/dir/next.html".into() });
    assert_eq!(p.tap(10.0, 70.0), TapResult::None);
}

#[test]
fn padded_stride_rows_are_written_without_touching_padding() {
    let mut p = page(BOXES);
    let stride = (W * 4 + 64) as usize;
    let mut buf = vec![7u8; stride * H as usize];
    p.render(&mut buf, stride).unwrap();
    assert_eq!(&buf[(W * 4) as usize..stride], &[7u8; 64][..], "row padding untouched");
    let i = 20 * stride + 30 * 4;
    assert_eq!(&buf[i..i + 4], &[255, 0, 0, 255]);
}

#[test]
fn resize_relayouts() {
    let mut p = page(r#"<html><body style="margin:0;background:#000"><div style="width:50%;height:10px;background:#fff"></div></body></html>"#);
    p.render_to_vec();
    p.resize(ViewportSize::new(100, 100, 1.0));
    assert!(p.needs_frame());
    let buf = p.render_to_vec();
    let at = |x: u32| buf[((5 * 100 + x) * 4) as usize];
    assert_eq!(at(45), 255);
    assert_eq!(at(55), 0, "50% of the new 100px width");
}

#[test]
fn tap_after_scroll_uses_document_coordinates() {
    let mut p = page(r#"<html><body style="margin:0">
        <div style="height:100px"></div>
        <a href="target.html" style="display:block;height:50px">x</a>
        <div style="height:2000px"></div></body></html>"#);
    p.render_to_vec();
    assert!(p.scroll_by(0.0, 100.0));
    // The link now occupies viewport y 0..50.
    assert_eq!(p.tap(10.0, 20.0), TapResult::Link { href: "https://example.test/dir/target.html".into() });
    assert_eq!(p.tap(10.0, 120.0), TapResult::None);
}

#[test]
fn page_without_background_paints_opaque_white_canvas() {
    let mut p = page("<html><body>hi</body></html>");
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 150, 250), [255, 255, 255, 255]);
    assert!(buf.chunks_exact(4).all(|c| c[3] == 255), "every pixel must be opaque");
}
