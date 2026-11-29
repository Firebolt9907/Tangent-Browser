//! DOM-binding tests: real V8 executing against Blitz's DOM.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use blitz_dom::DocumentConfig;
use blitz_html::{HtmlDocument, HtmlProvider};
use tangent_js::ScriptHost;

fn page(html: &str) -> (Rc<RefCell<HtmlDocument>>, ScriptHost) {
    let config = DocumentConfig { html_parser_provider: Some(Arc::new(HtmlProvider)), ..Default::default() };
    let doc = Rc::new(RefCell::new(HtmlDocument::from_html(html, config)));
    let host = ScriptHost::new(doc.clone(), "https://example.test/dir/page.html");
    (doc, host)
}

fn eval(h: &mut ScriptHost, src: &str) -> String {
    h.eval(src).unwrap_or_else(|e| panic!("script failed: {e}\n{src}"))
}

#[test]
fn inline_scripts_run_in_order_and_mutate_the_dom() {
    let (doc, mut h) = page(r#"<html><head><title>T</title></head><body>
        <p id="a">one</p>
        <script>document.getElementById('a').textContent = 'two'; window.order = ['s1'];</script>
        <script>order.push('s2'); document.body.appendChild(document.createElement('div')).id = 'added';</script>
        <script type="application/json">{"not": "a script"}</script>
        </body></html>"#);
    h.run_document_scripts();
    assert!(h.take_mutated());
    assert_eq!(eval(&mut h, "order.join()"), "s1,s2");
    let d = doc.borrow();
    let a = d.get_element_by_id("a").unwrap();
    assert_eq!(d.get_node(a).unwrap().text_content(), "two");
    assert!(d.get_element_by_id("added").is_some());
    assert!(h.take_console().is_empty());
}

#[test]
fn node_api_tree_navigation_and_identity() {
    let (_d, mut h) = page("<html><body><ul id=l><li class=x>1</li><li>2</li><li class='x y'>3</li></ul></body></html>");
    assert_eq!(eval(&mut h, "document.querySelectorAll('li.x').length"), "2");
    assert_eq!(eval(&mut h, "document.getElementById('l') === document.querySelector('ul')"), "true");
    assert_eq!(eval(&mut h, "document.querySelector('li').nextElementSibling.textContent"), "2");
    assert_eq!(eval(&mut h, "document.getElementById('l').children.map(e => e.tagName).join()"), "LI,LI,LI");
    assert_eq!(eval(&mut h, "document.querySelector('li').parentNode.id"), "l");
    assert_eq!(eval(&mut h, "document.body.contains(document.querySelector('li'))"), "true");
    assert_eq!(eval(&mut h, "document.querySelector('li:last-child').closest('ul').id"), "l");
    assert_eq!(eval(&mut h, "document.getElementsByClassName('y')[0].textContent"), "3");
    assert_eq!(eval(&mut h, "document.querySelector('li') instanceof Element && document instanceof Node"), "true");
}

#[test]
fn attributes_classlist_dataset_style() {
    let (doc, mut h) = page("<html><body><div id=d class='a b' data-user-id='7'></div></body></html>");
    eval(&mut h, r#"
        const d = document.getElementById('d');
        d.classList.add('c'); d.classList.remove('a'); d.classList.toggle('b');
        d.setAttribute('title', 'hi');
        d.dataset.userId = '8'; d.dataset.fooBar = 'x';
        d.style.backgroundColor = 'red'; d.style.setProperty('margin-top', '4px');
    "#);
    assert_eq!(eval(&mut h, "d.className"), "c");
    assert_eq!(eval(&mut h, "d.getAttribute('data-user-id') + d.getAttribute('data-foo-bar')"), "8x");
    assert_eq!(eval(&mut h, "d.style.backgroundColor + '|' + d.style.marginTop"), "red|4px");
    assert_eq!(eval(&mut h, "d.hasAttribute('title') && !d.hasAttribute('nope')"), "true");
    let d = doc.borrow();
    let id = d.get_element_by_id("d").unwrap();
    let style = d.get_node(id).unwrap().element_data().unwrap().attr(blitz_dom::local_name!("style")).unwrap_or("").to_owned();
    assert!(style.contains("background-color") && style.contains("red"), "inline style attribute: {style}");
}

#[test]
fn inner_html_round_trip_and_outer_html() {
    let (_d, mut h) = page("<html><body><div id=c></div></body></html>");
    eval(&mut h, "document.getElementById('c').innerHTML = '<b>bold</b> and <i>it</i>'");
    assert_eq!(eval(&mut h, "document.querySelectorAll('#c b, #c i').length"), "2");
    assert_eq!(eval(&mut h, "document.getElementById('c').textContent"), "bold and it");
    assert_eq!(eval(&mut h, "document.querySelector('b').outerHTML"), "<b>bold</b>");
}

#[test]
fn events_bubble_prevent_default_and_once() {
    let (doc, mut h) = page("<html><body><a id=lnk href='x.html'><span id=s>go</span></a></body></html>");
    eval(&mut h, r#"
        window.log = [];
        document.getElementById('s').addEventListener('click', e => log.push('span:' + e.target.id));
        document.getElementById('lnk').addEventListener('click', e => { log.push('a'); e.preventDefault(); });
        document.addEventListener('click', () => log.push('doc'), { once: true });
        window.addEventListener('click', () => log.push('win'));
    "#);
    let span = doc.borrow().get_element_by_id("s").unwrap();
    assert!(h.dispatch_click(span), "preventDefault must be reported to the host");
    assert_eq!(eval(&mut h, "log.join()"), "span:s,a,doc,win");
    h.dispatch_click(span);
    assert_eq!(eval(&mut h, "log.join()"), "span:s,a,doc,win,span:s,a,win", "once listener removed");
    eval(&mut h, "document.getElementById('s').addEventListener('click', e => e.stopPropagation())");
    eval(&mut h, "log.length = 0");
    assert!(!h.dispatch_click(span));
    assert_eq!(eval(&mut h, "log.join()"), "span:s");
}

#[test]
fn timers_are_host_driven_not_polled() {
    let (_d, mut h) = page("<html><body></body></html>");
    assert_eq!(h.next_timer_ms(), None, "no timers -> no wakeup");
    eval(&mut h, "window.fired = []; setTimeout(() => fired.push('t0'), 0); const iv = setInterval(() => { fired.push('iv'); if (fired.length > 2) clearInterval(iv); }, 1); setTimeout(() => fired.push('late'), 60000);");
    let next = h.next_timer_ms().unwrap();
    assert!(next <= 1.0, "{next}");
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        h.run_timers();
    }
    assert_eq!(eval(&mut h, "fired.join()"), "t0,iv,iv");
    let next = h.next_timer_ms().unwrap();
    assert!(next > 50_000.0, "only the 60 s timer remains: {next}");
}

#[test]
fn errors_go_to_console_with_line_numbers() {
    let (_d, mut h) = page("<html><body><script>\nconsole.log('hi', {a: 1});\nnull.boom;\n</script><script src='ext.js'></script></body></html>");
    h.run_document_scripts();
    let c = h.take_console();
    assert_eq!(c[0].text, r#"hi {"a":1}"#);
    assert!(c.iter().any(|m| m.level == "error" && m.text.contains("TypeError") && m.text.contains("line 3")), "{c:?}");
    assert!(c.iter().any(|m| m.level == "warn" && m.text.contains("ext.js")), "external script reported, not skipped silently: {c:?}");
}

#[test]
fn natives_are_not_reachable_from_page_script() {
    let (_d, mut h) = page("<html><body></body></html>");
    assert_eq!(eval(&mut h, "typeof tg + typeof __tg + Object.getOwnPropertyNames(globalThis).filter(n => /^__/.test(n)).length"), "undefinedundefined0");
    assert!(h.eval("new Node()").is_err(), "wrappers cannot be forged");
}

#[test]
fn runaway_script_is_terminated_and_host_survives() {
    let (_d, mut h) = page("<html><body></body></html>");
    let t = std::time::Instant::now();
    let r = h.eval("for(;;){}");
    assert!(r.unwrap_err().contains("terminated"));
    assert!(t.elapsed() >= tangent_js::SCRIPT_TIMEOUT && t.elapsed() < tangent_js::SCRIPT_TIMEOUT * 2);
    assert_eq!(eval(&mut h, "1 + 1"), "2", "isolate usable after termination");
}

#[test]
fn location_and_url_resolution() {
    let (_d, mut h) = page("<html><body><a href='../up.html'>x</a></body></html>");
    assert_eq!(eval(&mut h, "location.hostname + location.pathname"), "example.test/dir/page.html");
    assert_eq!(eval(&mut h, "document.querySelector('a').href"), "https://example.test/up.html");
}

#[test]
fn pages_on_one_thread_share_an_isolate_but_not_globals() {
    let (_d1, mut a) = page("<html><body></body></html>");
    let (_d2, mut b) = page("<html><body></body></html>");
    eval(&mut a, "window.secret = 42");
    assert_eq!(eval(&mut b, "typeof window.secret"), "undefined");
}

/// Regression (yahoo.com, pinterest.com): mutating the child list of a node that cannot have
/// children panicked inside Blitz, and a panic in a V8 callback aborts the renderer process.
/// The DOM's pre-insertion checks must throw instead.
#[test]
fn invalid_tree_mutations_throw_instead_of_crashing() {
    let (doc, mut h) = page("<html><body><div id=d><!--note--><span id=s>x</span></div></body></html>");
    // textContent on a comment sets its data; it must not take the element path.
    assert_eq!(eval(&mut h, "const c = document.getElementById('d').firstChild; c.nodeType"), "8");
    eval(&mut h, "c.textContent = 'changed'; c.textContent = ''");
    // Children under a text node or a comment: HierarchyRequestError.
    assert_eq!(eval(&mut h, r#"
        const t = document.getElementById('s').firstChild;
        const errs = [];
        for (const parent of [t, c]) {
          try { parent.appendChild(document.createElement('b')); errs.push('none') }
          catch (e) { errs.push(String(e.message).split(':')[0]) }
        }
        errs.join()"#), "HierarchyRequestError,HierarchyRequestError");
    // A node may not be inserted into its own subtree.
    assert_eq!(eval(&mut h, r#"
        const d = document.getElementById('d');
        try { document.getElementById('s').appendChild(d); 'none' } catch (e) { 'threw' }"#),
        "threw");
    // insertBefore with a reference that is not a child of the parent: NotFoundError.
    assert_eq!(eval(&mut h, r#"
        try { document.body.insertBefore(document.createElement('i'), document.getElementById('s')); 'none' }
        catch (e) { e.message.split(':')[0] }"#), "NotFoundError");
    // The document is intact and still renders-ready.
    let d = doc.borrow();
    assert!(d.get_element_by_id("s").is_some());
    assert_eq!(d.get_node(d.get_element_by_id("d").unwrap()).unwrap().children.len(), 2);
}

/// webpack's automatic publicPath reads `document.currentScript.src` (cnn.com failed without it).
#[test]
fn current_script_is_the_running_script_element() {
    let (_d, mut h) = page(r#"<html><body>
        <script id="first">window.seen = [document.currentScript && document.currentScript.id];</script>
        <script id="second">seen.push(document.currentScript.id);</script>
        </body></html>"#);
    h.run_document_scripts();
    assert_eq!(eval(&mut h, "seen.join()"), "first,second");
    assert_eq!(eval(&mut h, "String(document.currentScript)"), "null"); // outside a script
}

#[test]
fn reflected_attributes() {
    let (_d, mut h) = page(r#"<html><body><script id=s src="/js/app.js" async></script><img id=i></body></html>"#);
    assert_eq!(eval(&mut h, "document.getElementById('s').src"), "https://example.test/js/app.js");
    assert_eq!(eval(&mut h, "document.getElementById('s').async + ',' + document.getElementById('s').defer"), "true,false");
    assert_eq!(eval(&mut h, "const i = document.getElementById('i'); i.alt = 'x'; i.getAttribute('alt') + '|' + i.src"), "x|");
}

#[test]
fn viewport_and_match_media() {
    let config = blitz_dom::DocumentConfig {
        html_parser_provider: Some(Arc::new(HtmlProvider)),
        viewport: Some(blitz_traits::shell::Viewport::new(1080, 2400, 2.7, blitz_traits::shell::ColorScheme::Light)),
        ..Default::default()
    };
    let doc = Rc::new(RefCell::new(HtmlDocument::from_html("<html><body></body></html>", config)));
    let mut h = ScriptHost::new(doc, "https://example.test/");
    assert_eq!(eval(&mut h, "Math.round(innerWidth) + 'x' + Math.round(innerHeight) + '@' + devicePixelRatio.toFixed(1)"), "400x889@2.7");
    let q = |h: &mut ScriptHost, m: &str| eval(h, &format!("matchMedia({m:?}).matches"));
    assert_eq!(q(&mut h, "(max-width: 767px)"), "true");
    assert_eq!(q(&mut h, "(min-width: 768px)"), "false");
    assert_eq!(q(&mut h, "screen and (orientation: portrait)"), "true");
    assert_eq!(q(&mut h, "(hover: hover)"), "false");
    assert_eq!(q(&mut h, "(pointer: coarse)"), "true");
    assert_eq!(q(&mut h, "print"), "false");
    assert_eq!(q(&mut h, "not print"), "true");
    assert_eq!(q(&mut h, "(min-resolution: 2dppx)"), "true");
    assert_eq!(q(&mut h, "(prefers-color-scheme: dark)"), "false");
    assert_eq!(q(&mut h, "(some-unknown-feature)"), "false");
}

#[test]
fn document_cookie_view_and_writes_go_to_the_embedder() {
    let (_d, mut h) = page("<html><body></body></html>");
    h.set_page_context("sid=abc", r#"{"saved":"1"}"#);
    assert_eq!(eval(&mut h, "document.cookie"), "sid=abc");
    eval(&mut h, "document.cookie = 'theme=dark; Path=/'; document.cookie = 'sid=; Max-Age=0'; document.cookie = 'h=1; HttpOnly'");
    assert_eq!(eval(&mut h, "document.cookie"), "theme=dark", "optimistic view: set, deleted, HttpOnly ignored");
    let ev = h.take_host_events();
    assert_eq!(ev.iter().filter(|(k, _)| k == "cookie").count(), 3, "every write is reported; the browser applies the rules");
    // localStorage is seeded from the embedder and writes are reported.
    assert_eq!(eval(&mut h, "localStorage.getItem('saved') + ',' + localStorage.length"), "1,1");
    eval(&mut h, "localStorage.setItem('k', 'v'); history.pushState(null, '', '/route')");
    let ev = h.take_host_events();
    assert!(ev.contains(&("storage".into(), r#"{"op":"set","k":"k","v":"v"}"#.into())), "{ev:?}");
    assert!(ev.contains(&("url".into(), "https://example.test/route".into())), "{ev:?}");
    // The browser's view replaces the optimistic one.
    h.host_message("cookies", "a=1");
    assert_eq!(eval(&mut h, "document.cookie"), "a=1");
    assert_eq!(eval(&mut h, "document.visibilityState + ',' + document.hidden + ',' + document.domain"), "visible,false,example.test");
}

#[test]
fn promise_callbacks_run_after_a_script() {
    let (_d, mut h) = page("<html><body></body></html>");
    eval(&mut h, "window.x = 0; Promise.resolve().then(() => { window.x = 1 }); queueMicrotask && 0");
    assert_eq!(eval(&mut h, "String(window.x)"), "1");
}

#[test]
fn url_is_mutable_and_search_params_are_linked() {
    let (_d, mut h) = page("<html><body></body></html>");
    assert_eq!(eval(&mut h, "const u = new URL('https://a.test/x?q=1#h'); u.pathname = '/y z'; u.searchParams.set('q', '2'); u.searchParams.append('r', 'a b'); u.hash = ''; u.href"),
        "https://a.test/y%20z?q=2&r=a+b");
    assert_eq!(eval(&mut h, "const v = new URL('https://a.test/'); v.search = '?k=v'; v.searchParams.get('k') + ',' + [...v.searchParams.keys()].join() + ',' + URL.canParse('nope')"), "v,k,false");
}

#[test]
fn css_supports_uses_the_real_parser() {
    let (_d, mut h) = page("<html><body></body></html>");
    assert_eq!(eval(&mut h, "[CSS.supports('display', 'grid'), CSS.supports('display', 'nonsense'), CSS.supports('(display: flex) and (gap: 1px)'), CSS.supports('not (color: banana)'), CSS.supports('selector(:has(a))')].join()"),
        "true,false,true,true,true");
}

#[test]
fn websocket_runs_through_the_embedder() {
    let (_d, mut h) = page("<html><body></body></html>");
    eval(&mut h, "window.log = []; const ws = new WebSocket('wss://chat.test/s'); ws.onopen = () => { log.push('open'); ws.send('hi'); }; ws.onmessage = (e) => log.push('msg:' + e.data); ws.onclose = (e) => log.push('close:' + e.code);");
    let ev = h.take_host_events();
    assert_eq!(ev[0].0, "ws-open");
    assert!(ev[0].1.contains("wss://chat.test/s"), "{ev:?}");
    h.host_message("ws", r#"{"id":1,"ev":"open","protocol":""}"#);
    h.host_message("ws", r#"{"id":1,"ev":"message","text":"hello"}"#);
    h.host_message("ws", r#"{"id":1,"ev":"close","code":1000,"reason":"","clean":true}"#);
    assert_eq!(eval(&mut h, "log.join()"), "open,msg:hello,close:1000");
    assert!(h.take_host_events().iter().any(|(k, d)| k == "ws-send" && d.contains("\"text\":\"hi\"")));
}
