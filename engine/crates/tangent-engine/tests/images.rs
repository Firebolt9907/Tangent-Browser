//! Images through a host ResourceLoader: decode, layout (intrinsic + CSS size), paint.

use std::{collections::HashMap, io::Cursor, sync::Arc};

use tangent_engine::{Page, ViewportSize};

const W: u32 = 100;

fn encode(fmt: image::ImageFormat, w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, fmt).unwrap();
    out.into_inner()
}

fn loader(files: Vec<(&'static str, Vec<u8>)>) -> Arc<dyn tangent_engine::ResourceLoader> {
    let map: HashMap<String, Vec<u8>> = files.into_iter().map(|(k, v)| (format!("https://assets.test/{k}"), v)).collect();
    Arc::new(move |url: &str| map.get(url).cloned().ok_or_else(|| "not packaged".to_owned()))
}

fn px(buf: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

#[test]
fn img_elements_decode_and_paint_at_their_layout_size() {
    let l = loader(vec![
        ("red.png", encode(image::ImageFormat::Png, 4, 4, [255, 0, 0])),
        ("blue.jpg", encode(image::ImageFormat::Jpeg, 8, 8, [0, 0, 255])),
    ]);
    let mut p = Page::load_html_with(
        r#"<html><body style="margin:0;background:#fff">
           <img src="red.png" style="display:block;width:100px;height:40px">
           <img src="blue.jpg" style="display:block;width:50px;height:40px">
           </body></html>"#,
        Some("https://assets.test/"),
        ViewportSize::new(W, 100, 1.0),
        Some(l),
    );
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 50, 20), [255, 0, 0], "PNG scaled to 100x40");
    let b = px(&buf, 20, 60);
    assert!(b[2] > 240 && b[0] < 15 && b[1] < 15, "JPEG (lossy) ~blue: {b:?}");
    assert_eq!(px(&buf, 80, 60), [255, 255, 255], "second image is only 50px wide");
    assert!(p.take_console().is_empty());
}

#[test]
fn intrinsic_size_is_used_without_css_size() {
    let l = loader(vec![("g.png", encode(image::ImageFormat::Png, 30, 20, [0, 255, 0]))]);
    let mut p = Page::load_html_with(
        r#"<html><body style="margin:0;background:#fff"><img src="g.png" style="display:block"></body></html>"#,
        Some("https://assets.test/"), ViewportSize::new(W, 100, 1.0), Some(l));
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 25, 15), [0, 255, 0]);
    assert_eq!(px(&buf, 35, 15), [255, 255, 255]);
    assert_eq!(px(&buf, 25, 25), [255, 255, 255]);
}

#[test]
fn css_background_images_and_stylesheets_load() {
    let l = loader(vec![
        ("tile.png", encode(image::ImageFormat::Png, 2, 2, [255, 0, 255])),
        ("site.css", b"#box { width: 60px; height: 60px; background-image: url(tile.png); }".to_vec()),
    ]);
    let mut p = Page::load_html_with(
        r#"<html><head><link rel="stylesheet" href="site.css"></head><body style="margin:0;background:#fff"><div id="box"></div></body></html>"#,
        Some("https://assets.test/"), ViewportSize::new(W, 100, 1.0), Some(l));
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 30, 30), [255, 0, 255], "external stylesheet applied and background tiled");
    assert_eq!(px(&buf, 80, 30), [255, 255, 255]);
}

#[test]
fn missing_resources_are_reported_not_faked() {
    let l = loader(vec![]);
    let mut p = Page::load_html_with(
        r#"<html><body><img src="nope.png"></body></html>"#,
        Some("https://assets.test/"), ViewportSize::new(W, 100, 1.0), Some(l));
    p.render_to_vec();
    let c = p.take_console();
    assert!(c.iter().any(|(lvl, t)| lvl == "warn" && t.contains("nope.png")), "{c:?}");
}

#[test]
fn host_fetched_resources_arrive_asynchronously_and_cascade() {
    let mut p = Page::load_html_host_fetched(
        r#"<html><head><link rel="stylesheet" href="/s.css"></head>
           <body style="margin:0;background:#fff"><div id="box"></div><img src="/g.png" style="display:block;width:50px;height:10px"></body></html>"#,
        Some("https://site.test/dir/page.html"),
        ViewportSize::new(W, 100, 1.0),
    );
    // Nothing is fetched by the engine itself: requests queue for the host.
    let mut reqs = p.take_resource_requests();
    reqs.sort_by(|a, b| a.1.cmp(&b.1));
    let urls: Vec<&str> = reqs.iter().map(|(_, u)| u.as_str()).collect();
    assert_eq!(urls, ["https://site.test/g.png", "https://site.test/s.css"]);
    assert!(p.take_resource_requests().is_empty(), "drained");

    // Page renders before resources arrive (no blocking on the network).
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 30, 30), [255, 255, 255]);

    for (id, url) in reqs {
        let body = if url.ends_with(".css") {
            b"#box { width: 60px; height: 60px; background-image: url(t.png) }".to_vec()
        } else {
            encode(image::ImageFormat::Png, 1, 1, [0, 255, 0])
        };
        p.deliver_resource(id, Ok(body));
    }
    assert!(p.needs_frame(), "delivery records damage");
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 10, 65), [0, 255, 0], "img decoded and painted");

    // The stylesheet's own image is requested during that resolve, relative to the CSS URL.
    let more = p.take_resource_requests();
    assert_eq!(more.iter().map(|(_, u)| u.as_str()).collect::<Vec<_>>(), ["https://site.test/t.png"]);
    p.deliver_resource(more[0].0, Ok(encode(image::ImageFormat::Png, 2, 2, [255, 0, 255])));
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 30, 30), [255, 0, 255], "background from the late stylesheet");

    // Late/duplicate deliveries are ignored; failures are reported.
    p.deliver_resource(more[0].0, Ok(vec![1, 2, 3]));
    p.deliver_resource(9999, Err("x".into()));
    assert!(p.take_console().is_empty());
}

#[test]
fn host_fetch_failures_reach_the_console() {
    let mut p = Page::load_html_host_fetched(r#"<html><body><img src="a.png"></body></html>"#,
        Some("https://site.test/"), ViewportSize::new(W, 100, 1.0));
    let (id, _) = p.take_resource_requests()[0].clone();
    p.deliver_resource(id, Err("HTTP 404".into()));
    let c = p.take_console();
    assert!(c.iter().any(|(_, t)| t.contains("a.png") && t.contains("404")), "{c:?}");
}

/// SVG images (logos, icons — news.ycombinator.com's "Y", Wikipedia's wordmark) via usvg.
#[test]
fn svg_images_render() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10">
        <rect width="10" height="10" fill="#00ff00"/></svg>"##.to_vec();
    let mut p = Page::load_html_with(
        r#"<html><body style="margin:0;background:#fff"><img src="g.svg" style="display:block;width:60px;height:30px"></body></html>"#,
        Some("https://assets.test/"),
        ViewportSize::new(W, 100, 1.0),
        Some(loader(vec![("g.svg", svg)])),
    );
    let buf = p.render_to_vec();
    assert_eq!(px(&buf, 30, 15), [0, 255, 0], "SVG painted at its CSS size");
    assert_eq!(px(&buf, 80, 15), [255, 255, 255], "and only there");
}
