//! Client-rendered pages: script networking (fetch, XHR, inserted scripts), ES modules, and the
//! DOM APIs frameworks depend on. A synchronous in-memory `ResourceLoader` stands in for the
//! network broker; the same request path is used on Android (`HostNetProvider`).
#![cfg(feature = "js")]

use std::{collections::HashMap, sync::Arc};

use tangent_engine::{Page, ViewportSize};

const BASE: &str = "https://app.test/";

fn site(files: &[(&str, &str)]) -> Arc<dyn tangent_engine::ResourceLoader> {
    let map: HashMap<String, Vec<u8>> = files.iter().map(|(k, v)| (format!("{BASE}{k}"), v.as_bytes().to_vec())).collect();
    Arc::new(move |url: &str| match map.get(url) {
        Some(b) => Ok(b.clone()),
        None if url.starts_with(BASE) => Err("HTTP 404".to_owned()),
        None => Err("connection refused".to_owned()), // a network failure, not an HTTP status
    })
}

fn load(html: &str, files: &[(&str, &str)]) -> Page {
    let mut p = Page::load_html_with(html, Some(BASE), ViewportSize::new(200, 200, 1.0), Some(site(files)));
    // Let timers (macrotasks such as MessageChannel/setTimeout 0) run, like the renderer does.
    for _ in 0..20 {
        match p.next_timer_ms() {
            Some(ms) if ms <= 50.0 => {
                std::thread::sleep(std::time::Duration::from_millis(ms as u64));
                p.run_timers();
            }
            _ => break,
        }
    }
    p.render_to_vec();
    p
}

fn js(p: &mut Page, src: &str) -> String {
    p.eval(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
}

fn errors(p: &mut Page) -> Vec<String> {
    p.take_console().into_iter().filter(|(l, _)| l == "error").map(|(_, m)| m).collect()
}

#[test]
fn fetch_json_and_http_errors() {
    let mut p = load(
        r#"<html><body><div id=out></div><script>
          fetch('/api/items.json').then(r => r.json()).then(items => {
            document.getElementById('out').textContent = items.map(i => i.name).join(',');
          });
          fetch('/missing').then(r => { window.missing = r.status + ':' + r.ok; });
          fetch('https://other.test/x').catch(e => { window.netError = e instanceof TypeError; });
        </script></body></html>"#,
        &[("api/items.json", r#"[{"name":"a"},{"name":"b"}]"#)],
    );
    assert_eq!(js(&mut p, "document.getElementById('out').textContent"), "a,b");
    assert_eq!(js(&mut p, "window.missing"), "404:false", "HTTP errors resolve with !ok, not reject");
    assert_eq!(js(&mut p, "String(window.netError)"), "true");
}

#[test]
fn xhr_loads_text_and_json() {
    let mut p = load(
        r#"<html><body><script>
          const x = new XMLHttpRequest();
          x.open('GET', 'data.json');
          x.responseType = 'json';
          x.onload = () => { window.got = x.status + ':' + x.response.v + ':' + x.readyState; };
          x.send();
        </script></body></html>"#,
        &[("data.json", r#"{"v":42}"#)],
    );
    assert_eq!(js(&mut p, "window.got"), "200:42:4");
}

#[test]
fn module_scripts_with_static_and_dynamic_imports() {
    let mut p = load(
        r#"<html><body><div id=app></div><script type="module" src="/js/main.js"></script>
           <script nomodule>window.legacy = true;</script></body></html>"#,
        &[
            ("js/main.js", "import { greet } from './greet.js';\nimport('./late.js').then(m => { window.late = m.default; });\ndocument.getElementById('app').textContent = greet('modules') + '|' + import.meta.url;"),
            ("js/greet.js", "export const greet = (n) => 'hello ' + n;"),
            ("js/late.js", "export default 'dynamic';"),
        ],
    );
    assert_eq!(js(&mut p, "document.getElementById('app').textContent"), "hello modules|https://app.test/js/main.js");
    assert_eq!(js(&mut p, "window.late"), "dynamic");
    assert_eq!(js(&mut p, "String(window.legacy)"), "undefined", "nomodule scripts are skipped");
    assert!(errors(&mut p).is_empty());
}

#[test]
fn module_errors_are_reported_not_swallowed() {
    let mut p = load(
        r#"<html><body><script type="module">import './missing.js'; window.ran = true;</script>
           <script type="module">import 'react';</script></body></html>"#,
        &[],
    );
    assert_eq!(js(&mut p, "String(window.ran)"), "undefined");
    let e = errors(&mut p).join("\n");
    assert!(e.contains("missing.js"), "{e}");
    assert!(e.contains("bare specifiers"), "{e}");
}

#[test]
fn inserted_scripts_run_and_fire_load() {
    let mut p = load(
        r#"<html><head></head><body><script>
          const s = document.createElement('script');
          s.src = '/chunk.js';
          s.onload = () => { window.loaded = window.chunk; };
          document.head.appendChild(s);
          const inline = document.createElement('script');
          inline.textContent = 'window.inlineRan = document.currentScript === inline;';
          document.body.appendChild(inline);
          document.body.insertAdjacentHTML('beforeend', '<script>window.viaHtml = true<\/script>');
        </script></body></html>"#,
        &[("chunk.js", "window.chunk = 'chunk ok';")],
    );
    assert_eq!(js(&mut p, "window.loaded"), "chunk ok");
    assert_eq!(js(&mut p, "String(window.inlineRan)"), "true");
    assert_eq!(js(&mut p, "String(window.viaHtml)"), "undefined", "scripts created by innerHTML never run");
}

#[test]
fn custom_elements_mutation_observer_and_fragments() {
    let mut p = load(
        r#"<html><body><x-greeting name="early"></x-greeting><script>
          class Greeting extends HTMLElement {
            static get observedAttributes() { return ['name']; }
            connectedCallback() { this.textContent = 'hi ' + this.getAttribute('name'); }
            attributeChangedCallback(n, o, v) { if (this.isConnected) this.textContent = 'hi ' + v; }
          }
          customElements.define('x-greeting', Greeting);
          const late = document.createElement('x-greeting');
          late.setAttribute('name', 'late');
          document.body.appendChild(late);
          window.records = 0;
          new MutationObserver(rs => { window.records += rs.length; }).observe(document.body, { childList: true, subtree: true });
          document.body.appendChild(document.createElement('p'));
          const f = document.createDocumentFragment();
          f.append('a', document.createElement('b'), 'c');
          window.walk = [f.firstChild.nodeValue, f.firstChild.nextSibling.nodeName, f.lastChild.previousSibling.nodeName].join();
        </script></body></html>"#,
        &[],
    );
    assert_eq!(js(&mut p, "[...document.querySelectorAll('x-greeting')].map(e => e.textContent).join()"), "hi early,hi late");
    assert_eq!(js(&mut p, "document.querySelector('x-greeting') instanceof HTMLElement"), "true");
    assert_eq!(js(&mut p, "window.records"), "1");
    assert_eq!(js(&mut p, "window.walk"), "a,B,B");
}

#[test]
fn platform_basics_frameworks_use() {
    let mut p = load("<html><body><div id=d style='width:50px;height:20px'></div></body></html>", &[]);
    assert_eq!(js(&mut p, "new TextDecoder().decode(new TextEncoder().encode('héllo ✓'))"), "héllo ✓");
    assert_eq!(js(&mut p, "atob(btoa('tangent'))"), "tangent");
    assert_eq!(js(&mut p, "crypto.randomUUID().length"), "36");
    assert_eq!(js(&mut p, "const r = document.getElementById('d').getBoundingClientRect(); r.width + 'x' + r.height"), "50x20");
    assert_eq!(js(&mut p, "getComputedStyle(document.getElementById('d')).width"), "50px");
    assert_eq!(js(&mut p, "history.pushState({a:1}, '', '/route?x=1'); location.pathname + location.search + ':' + history.state.a"), "/route?x=1:1");
    assert_eq!(js(&mut p, "localStorage.setItem('k', 'v'); localStorage.getItem('k')"), "v");
    assert_eq!(js(&mut p, "document.createElementNS('http://www.w3.org/2000/svg', 'svg').namespaceURI"), "http://www.w3.org/2000/svg");
    assert_eq!(js(&mut p, "structuredClone({a: [1, new Map([[1, 2]])]}).a[1].get(1)"), "2");
}

/// CSS-in-JS libraries add rules with `style.sheet.insertRule` (no text); they must apply.
#[test]
fn insert_rule_styles_are_applied() {
    let mut p = load(
        r#"<html><head><style id=s></style></head><body style="margin:0"><div class="x" style="height:20px"></div><script>
          const sheet = document.getElementById('s').sheet;
          sheet.insertRule('.x { background: rgb(0, 0, 255) }', sheet.cssRules.length);
          window.count = sheet.cssRules.length + ':' + document.styleSheets.length;
        </script></body></html>"#,
        &[],
    );
    assert_eq!(js(&mut p, "window.count"), "1:1");
    let buf = p.render_to_vec();
    assert_eq!(&buf[(5 * 200 + 5) * 4..(5 * 200 + 5) * 4 + 3], &[0, 0, 255]);
}
