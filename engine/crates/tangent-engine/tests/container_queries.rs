//! CSS container queries (`@container`). Blitz leaves them unimplemented; Tangent answers them
//! from the previous layout and re-resolves when a container's size changes (DECISIONS.md D10).
//! Real-site motivation: cnn.com's mobile layout lives entirely inside `@container` rules.

use tangent_engine::{Page, ViewportSize};

const W: u32 = 200;
const H: u32 = 100;

fn px(buf: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2]]
}

fn render(html: &str) -> Vec<u8> {
    Page::load_html(html, None, ViewportSize::new(W, H, 1.0)).render_to_vec()
}

fn doc(container_width: &str, query: &str) -> String {
    format!(r#"<html><head><style>
      body {{ margin: 0 }}
      .c {{ container: card / inline-size; width: {container_width}; }}
      .box {{ height: 50px; background: rgb(255, 0, 0); }}
      @container card {query} {{ .box {{ background: rgb(0, 255, 0); }} }}
    </style></head><body><div class="c"><div class="box"></div></div></body></html>"#)
}

#[test]
fn matching_container_query_applies() {
    assert_eq!(px(&render(&doc("150px", "(width <= 599px)")), 10, 10), [0, 255, 0]);
}

#[test]
fn non_matching_container_query_does_not_apply() {
    assert_eq!(px(&render(&doc("150px", "(min-width: 160px)")), 10, 10), [255, 0, 0]);
}

#[test]
fn query_uses_the_containers_content_box_not_the_viewport() {
    // The viewport is 200px wide; the container is 50% of it.
    assert_eq!(px(&render(&doc("50%", "(width > 120px)")), 10, 10), [255, 0, 0]);
    assert_eq!(px(&render(&doc("50%", "(width <= 100px)")), 10, 10), [0, 255, 0]);
}

#[test]
fn container_query_can_change_layout_not_just_color() {
    // A two-column grid that collapses to one column inside narrow containers (the cnn.com case).
    let html = r#"<html><head><style>
      body { margin: 0 }
      .c { container-type: inline-size; width: 120px; }
      .g { display: grid; grid-template-columns: 300px 1fr; }
      @container (width <= 599px) { .g { grid-template-columns: 1fr; } }
      .cell { height: 20px; background: rgb(0, 0, 255); }
    </style></head><body><div class="c"><div class="g"><div class="cell"></div><div class="cell"></div></div></div></body></html>"#;
    let buf = render(html);
    assert_eq!(px(&buf, 10, 30), [0, 0, 255], "second cell wraps to a second row in one column");
    assert_eq!(px(&buf, 150, 10), [255, 255, 255], "nothing laid out beyond the 120px container");
}
