// Tangent DOM prelude. Evaluated once per page context; returns a factory that receives the
// native primitives (`tg`) and returns host hooks. `tg` is captured here and never exposed on the
// global object, so page script can only reach the DOM through the standard API below.
//
// Scope (see COMPATIBILITY.md): Node/Element/Text/Document basics, selectors, attributes,
// classList, dataset, inline style, innerHTML/outerHTML, events with bubbling and
// preventDefault, timers, console, location (read-only), performance.now.
(function (tg) {
  'use strict';
  const global = globalThis;
  const wrappers = new Map();      // node id -> wrapper (identity: same node, same object)
  const listeners = new Map();     // node id | 'window' -> Map(type -> [listener])
  const ID = Symbol('nodeId');

  function wrap(id) {
    if (id === -1 || id === null || id === undefined) return null;
    let w = wrappers.get(id);
    if (w) return w;
    switch (tg.nodeType(id)) {
      case 1: w = new (elementClass(id))(ID, id); break;
      case 3: w = new Text(ID, id); break;
      case 9: w = new Document(ID, id); break;
      case 8: w = new Comment(ID, id); break;
      default: return null;
    }
    wrappers.set(id, w);
    return w;
  }
  const idOf = (node) => {
    if (!(node instanceof Node)) throw new TypeError('parameter is not of type Node');
    return node[ID];
  };
  // NodeList / HTMLCollection: real classes (pages patch NodeList.prototype) over frozen arrays,
  // so indexing, length, iteration and the Array methods all work.
  class NodeList extends Array {
    item(i) { return this[i] ?? null; }
    static get [Symbol.species]() { return Array; } // map/filter return plain arrays
  }
  class HTMLCollection extends NodeList {
    namedItem(n) { return this.find((e) => e.id === n || e.getAttribute?.('name') === n) ?? null; }
  }
  const toList = (ids) => {
    const a = ids.map(wrap).filter(Boolean);
    Object.setPrototypeOf(a, HTMLCollection.prototype);
    return Object.freeze(a);
  };

  // ---- events ----------------------------------------------------------------------------
  class Event {
    constructor(type, init = {}) {
      this.type = String(type);
      this.bubbles = !!init.bubbles;
      this.cancelable = !!init.cancelable;
      this.defaultPrevented = false;
      this.target = null;
      this.currentTarget = null;
      this.timeStamp = tg.now();
      this._stop = false;
      this._stopNow = false;
    }
    preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
    stopPropagation() { this._stop = true; }
    stopImmediatePropagation() { this._stop = true; this._stopNow = true; }
  }
  class CustomEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.detail = init.detail ?? null; }
  }

  // Unqualified calls (`addEventListener('load', f)` in page script) arrive with `this` undefined
  // because the prelude is strict; browsers treat those as the window.
  const keyOf = (t) => (t == null || t === global ? 'window' : (t[ID] ?? t)); // non-node targets key by identity
  class EventTarget {
    addEventListener(type, fn, opts) {
      if (typeof fn !== 'function' && !(fn && typeof fn.handleEvent === 'function')) return;
      const key = keyOf(this);
      let byType = listeners.get(key);
      if (!byType) listeners.set(key, (byType = new Map()));
      let list = byType.get(type);
      if (!list) byType.set(type, (list = []));
      if (list.some((l) => l.fn === fn)) return;
      list.push({ fn, once: !!(opts && typeof opts === 'object' && opts.once) });
    }
    removeEventListener(type, fn) {
      const list = listeners.get(keyOf(this))?.get(type);
      if (!list) return;
      const i = list.findIndex((l) => l.fn === fn);
      if (i >= 0) list.splice(i, 1);
    }
    dispatchEvent(ev) {
      dispatch(this ?? global, ev);
      return !ev.defaultPrevented;
    }
  }

  function invoke(target, ev) {
    const list = listeners.get(keyOf(target))?.get(ev.type);
    ev.currentTarget = target;
    if (list) {
      for (const l of list.slice()) {
        if (l.once) EventTarget.prototype.removeEventListener.call(target, ev.type, l.fn);
        try {
          if (typeof l.fn === 'function') l.fn.call(target, ev); else l.fn.handleEvent(ev);
        } catch (e) {
          tg.log('error', 'Uncaught ' + (e && e.stack ? e.stack : String(e)));
        }
        if (ev._stopNow) break;
      }
    }
    // on<type> handler properties (e.g. el.onclick = fn). Inline HTML attributes are not run.
    const h = target['on' + ev.type];
    if (typeof h === 'function' && !ev._stopNow) {
      try { if (h.call(target, ev) === false) ev.preventDefault(); }
      catch (e) { tg.log('error', 'Uncaught ' + String(e)); }
    }
  }

  function dispatch(target, ev) {
    ev.target = target;
    const path = [target];
    if (target instanceof Node) {
      for (let p = target.parentNode; p; p = p.parentNode) path.push(p);
      if (path[path.length - 1] instanceof Document) path.push(global);
    }
    for (const t of path) {
      invoke(t, ev);
      if (ev._stop || !ev.bubbles) break;
    }
    ev.currentTarget = null;
  }

  // ---- nodes -------------------------------------------------------------------------------
  class Node extends EventTarget {
    constructor(key, id) {
      super();
      if (key !== ID) {
        // `new MyElement()` / an upgrade: custom element constructors call super() with no key.
        id = customElementConstructing(new.target);
        if (id === -1) throw new TypeError('Illegal constructor');
        const existing = wrappers.get(id);
        if (existing) {
          // Upgrade: keep the element's identity (references taken before the upgrade stay
          // valid) — the derived constructor's `this` becomes this existing object.
          Object.setPrototypeOf(existing, new.target.prototype);
          return existing;
        }
        wrappers.set(id, this);
      }
      Object.defineProperty(this, ID, { value: id });
    }
    get nodeType() { return tg.nodeType(this[ID]); }
    get parentNode() { return wrap(tg.parent(this[ID])); }
    get parentElement() { const p = this.parentNode; return p instanceof Element ? p : null; }
    get childNodes() { return toList(tg.children(this[ID])); }
    get firstChild() { return this.childNodes[0] ?? null; }
    get lastChild() { const c = this.childNodes; return c[c.length - 1] ?? null; }
    get nextSibling() { return sibling(this, 1); }
    get previousSibling() { return sibling(this, -1); }
    get ownerDocument() { return document; }
    get isConnected() { let n = this; while (n.parentNode) n = n.parentNode; return n === document; }
    get textContent() { return tg.text(this[ID]); }
    set textContent(v) {
      tg.setText(this[ID], v == null ? '' : String(v));
      mutationRecord(this instanceof CharacterData ? 'characterData' : 'childList', this);
    }
    get nodeValue() { return this instanceof CharacterData ? this.data : null; }
    set nodeValue(v) { if (this instanceof CharacterData) this.data = v == null ? '' : String(v); }
    hasChildNodes() { return tg.children(this[ID]).length > 0; }
    contains(other) { for (let n = other; n; n = n.parentNode) if (n === this) return true; return false; }
    appendChild(child) { return this.insertBefore(child, null); }
    insertBefore(child, ref) {
      if (child instanceof DocumentFragment) {
        for (const c of child.childNodes) this.insertBefore(c, ref);
        return child;
      }
      if (child.contains(this)) throw new DOMException('The new child is an ancestor of the parent', 'HierarchyRequestError');
      const oldParent = child.parentNode;
      if (oldParent) nodeRemoved(oldParent, child);
      tg.insertBefore(this[ID], idOf(child), ref ? idOf(ref) : -1);
      nodeInserted(this, child);
      return child;
    }
    removeChild(child) {
      if (child.parentNode !== this) throw new DOMException('The node to be removed is not a child of this node', 'NotFoundError');
      tg.remove(idOf(child));
      nodeRemoved(this, child);
      return child;
    }
    replaceChild(newChild, oldChild) {
      this.insertBefore(newChild, oldChild);
      return this.removeChild(oldChild);
    }
    remove() { const p = this.parentNode; if (p) { tg.remove(this[ID]); nodeRemoved(p, this); } }
    append(...nodes) { for (const n of nodes) this.appendChild(typeof n === 'string' ? document.createTextNode(n) : n); }
    prepend(...nodes) { const first = this.firstChild; for (const n of nodes) this.insertBefore(typeof n === 'string' ? document.createTextNode(n) : n, first); }
  }
  function sibling(node, delta) {
    const p = tg.parent(node[ID]);
    if (p === -1) return null;
    const kids = tg.children(p);
    return wrap(kids[kids.indexOf(node[ID]) + delta] ?? -1);
  }
  for (const [k, v] of Object.entries({ ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11 })) {
    Node[k] = v; Node.prototype[k] = v;
  }

  class CharacterData extends Node {
    get data() { return tg.text(this[ID]); }
    set data(v) { tg.setText(this[ID], String(v)); mutationRecord('characterData', this); }
    get length() { return this.data.length; }
  }
  class Text extends CharacterData { get nodeName() { return '#text'; } }
  class Comment extends CharacterData { get nodeName() { return '#comment'; } }

  const camelToKebab = (p) => p.startsWith('--') ? p : p.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-');
  const kebabToCamel = (p) => p.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  function parseStyle(text) {
    const out = new Map();
    for (const decl of (text || '').split(';')) {
      const i = decl.indexOf(':');
      if (i > 0) out.set(decl.slice(0, i).trim().toLowerCase(), decl.slice(i + 1).trim());
    }
    return out;
  }

  class DOMTokenList {
    constructor(el) { this._el = el; }
    get _set() { return (this._el.getAttribute('class') || '').split(/\s+/).filter(Boolean); }
    _write(list) { this._el.setAttribute('class', list.join(' ')); }
    get length() { return this._set.length; }
    get value() { return this._el.getAttribute('class') || ''; }
    item(i) { return this._set[i] ?? null; }
    contains(t) { return this._set.includes(t); }
    add(...ts) { const s = this._set; for (const t of ts) if (!s.includes(t)) s.push(t); this._write(s); }
    remove(...ts) { this._write(this._set.filter((t) => !ts.includes(t))); }
    toggle(t, force) {
      const has = this.contains(t);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.add(t); else if (!want && has) this.remove(t);
      return want;
    }
    replace(a, b) { if (!this.contains(a)) return false; this._write(this._set.map((t) => (t === a ? b : t))); return true; }
    forEach(cb, thisArg) { this._set.forEach(cb, thisArg); }
    [Symbol.iterator]() { return this._set[Symbol.iterator](); }
    toString() { return this.value; }
  }

  class Element extends Node {
    get tagName() { return tg.tag(this[ID]); }
    get nodeName() { return this.tagName; }
    get localName() { return this.tagName.toLowerCase(); }
    get id() { return this.getAttribute('id') ?? ''; }
    set id(v) { this.setAttribute('id', v); }
    get className() { return this.getAttribute('class') ?? ''; }
    set className(v) { this.setAttribute('class', v); }
    get classList() { return new DOMTokenList(this); }
    get attributes() { return Object.freeze(tg.attrNames(this[ID]).map((name) => ({ name, value: tg.getAttr(this[ID], name) }))); }
    getAttribute(n) { return tg.getAttr(this[ID], String(n)); }
    getAttributeNames() { return tg.attrNames(this[ID]); }
    hasAttribute(n) { return tg.getAttr(this[ID], String(n)) !== null; }
    hasAttributes() { return tg.attrNames(this[ID]).length > 0; }
    setAttribute(n, v) {
      const name = String(n).toLowerCase();
      const old = attributeObserved(this, name) ? this.getAttribute(name) : undefined;
      tg.setAttr(this[ID], String(n), String(v));
      if (old !== undefined) attributeChanged(this, name, old, String(v));
    }
    removeAttribute(n) {
      const name = String(n).toLowerCase();
      const old = attributeObserved(this, name) ? this.getAttribute(name) : undefined;
      tg.removeAttr(this[ID], String(n));
      if (old !== undefined && old !== null) attributeChanged(this, name, old, null);
    }
    toggleAttribute(n, force) {
      const has = this.hasAttribute(n);
      const want = force === undefined ? !has : !!force;
      if (want && !has) this.setAttribute(n, ''); else if (!want && has) this.removeAttribute(n);
      return want;
    }
    get children() { return Object.freeze(this.childNodes.filter((n) => n instanceof Element)); }
    get childElementCount() { return this.children.length; }
    get firstElementChild() { return this.children[0] ?? null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] ?? null; }
    get nextElementSibling() { let n = this.nextSibling; while (n && !(n instanceof Element)) n = n.nextSibling; return n; }
    get previousElementSibling() { let n = this.previousSibling; while (n && !(n instanceof Element)) n = n.previousSibling; return n; }
    get innerHTML() { return tg.getHTML(this[ID], false); }
    set innerHTML(v) {
      tg.setHTML(this[ID], String(v));
      // Scripts created by innerHTML never run (HTML spec); custom elements inside are upgraded.
      for (const s of this.querySelectorAll('script')) startedScripts.add(s);
      upgradeDefined(this);
      subtreeConnected(this);
      mutationRecord('childList', this);
    }
    get outerHTML() { return tg.getHTML(this[ID], true); }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    querySelector(sel) { return wrap(tg.query(this[ID], String(sel))[0] ?? -1); }
    querySelectorAll(sel) { return toList(tg.query(this[ID], String(sel))); }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName(c) { return this.querySelectorAll(String(c).trim().split(/\s+/).map((x) => '.' + CSS.escape(x)).join('')); }
    matches(sel) { const p = this.parentNode || document; return p.querySelectorAll(sel).includes(this); }
    closest(sel) { for (let n = this; n instanceof Element; n = n.parentNode) if (n.matches(sel)) return n; return null; }
    click() { dispatch(this, new MouseEvent('click', { bubbles: true, cancelable: true })); }
    get style() {
      // The style attribute is the single source of truth: writes re-serialise it and Blitz
      // re-parses it, so reads (el.style.x, getAttribute('style')) always agree with rendering.
      const el = this;
      const read = () => parseStyle(el.getAttribute('style'));
      const write = (prop, value) => {
        const m = read();
        if (value === '') m.delete(prop); else m.set(prop, value);
        el.setAttribute('style', [...m].map(([k, v]) => `${k}: ${v}`).join('; '));
      };
      const api = {
        getPropertyValue: (p) => read().get(p) ?? '',
        setProperty: (p, v) => write(String(p).toLowerCase(), v == null ? '' : String(v)),
        removeProperty: (p) => { const old = read().get(p) ?? ''; write(String(p).toLowerCase(), ''); return old; },
        get cssText() { return el.getAttribute('style') ?? ''; },
        set cssText(v) { el.setAttribute('style', String(v)); },
      };
      return new Proxy(api, {
        get: (t, k) => (k in t ? t[k] : typeof k === 'string' ? read().get(camelToKebab(k)) ?? '' : undefined),
        set: (t, k, v) => {
          if (k === 'cssText') t.cssText = v; else write(camelToKebab(String(k)), v == null ? '' : String(v));
          return true;
        },
      });
    }
    get dataset() {
      const el = this;
      return new Proxy({}, {
        get: (_, k) => (typeof k === 'string' ? el.getAttribute('data-' + camelToKebab(k)) ?? undefined : undefined),
        set: (_, k, v) => { el.setAttribute('data-' + camelToKebab(String(k)), v); return true; },
        deleteProperty: (_, k) => { el.removeAttribute('data-' + camelToKebab(String(k))); return true; },
        has: (_, k) => el.hasAttribute('data-' + camelToKebab(String(k))),
        ownKeys: () => tg.attrNames(el[ID]).filter((n) => n.startsWith('data-')).map((n) => kebabToCamel(n.slice(5))),
        getOwnPropertyDescriptor: (_, k) => ({ enumerable: true, configurable: true, value: el.getAttribute('data-' + camelToKebab(String(k))) }),
      });
    }
    // Reflected form/link properties that scripts commonly touch.
    get href() { const h = this.getAttribute('href'); return h === null ? '' : new URL(h, location.href).href; }
    set href(v) { this.setAttribute('href', v); }
    // URL-valued: the resolved absolute URL ('' when absent), like href.
    get src() { const v = this.getAttribute('src'); return v === null ? '' : new URL(v, location.href).href; }
    set src(v) { this.setAttribute('src', v); }
    get value() { return this.getAttribute('value') ?? ''; }
    set value(v) { this.setAttribute('value', v); }
    get hidden() { return this.hasAttribute('hidden'); }
    set hidden(v) { this.toggleAttribute('hidden', !!v); }
  }
  // Reflected content attributes (HTML "reflect" rules): plain strings and booleans.
  for (const name of ['type', 'name', 'rel', 'alt', 'title', 'lang', 'dir', 'target', 'placeholder', 'charset', 'media', 'integrity']) {
    Object.defineProperty(Element.prototype, name, {
      get() { return this.getAttribute(name) ?? ''; },
      set(v) { this.setAttribute(name, v); },
      configurable: true,
    });
  }
  for (const [prop, attr] of [['async', 'async'], ['defer', 'defer'], ['disabled', 'disabled'], ['checked', 'checked'],
    ['required', 'required'], ['readOnly', 'readonly'], ['multiple', 'multiple'], ['noModule', 'nomodule']]) {
    Object.defineProperty(Element.prototype, prop, {
      get() { return this.hasAttribute(attr); },
      set(v) { this.toggleAttribute(attr, !!v); },
      configurable: true,
    });
  }
  Object.defineProperty(Element.prototype, 'crossOrigin', {
    get() { return this.getAttribute('crossorigin'); },
    set(v) { if (v === null) this.removeAttribute('crossorigin'); else this.setAttribute('crossorigin', v); },
    configurable: true,
  });


  // A fragment is backed by a real detached container node, so its children have real
  // parent/sibling links (frameworks walk fragments with firstChild/nextSibling).
  class DocumentFragment extends Node {
    constructor() { const id = tg.create('tangent-fragment'); super(ID, id); wrappers.set(id, this); }
    get nodeType() { return 11; }
    get nodeName() { return '#document-fragment'; }
    get children() { return Object.freeze(this.childNodes.filter((n) => n instanceof Element)); }
    get firstElementChild() { return this.children[0] ?? null; }
    get lastElementChild() { const c = this.children; return c[c.length - 1] ?? null; }
    get childElementCount() { return this.children.length; }
    querySelector(sel) { return wrap(tg.query(this[ID], String(sel))[0] ?? -1); }
    querySelectorAll(sel) { return toList(tg.query(this[ID], String(sel))); }
    getElementById(id) { return this.querySelector('#' + CSS.escape(String(id))); }
  }

  class Document extends Node {
    get nodeName() { return '#document'; }
    get documentElement() { return this.querySelector('html'); }
    get head() { return this.querySelector('head'); }
    get body() { return this.querySelector('body'); }
    get title() { const t = this.querySelector('title'); return t ? t.textContent.trim() : ''; }
    set title(v) {
      let t = this.querySelector('title');
      if (!t) { t = this.createElement('title'); (this.head || this.documentElement).appendChild(t); }
      t.textContent = v;
    }
    get readyState() { return readyState; }
    get currentScript() { return currentScript; }
    // No cookie jar yet (SECURITY.md): reads are empty, writes are dropped. Present so the very
    // common `document.cookie.match(...)` / `split(';')` does not throw.
    // The browser process owns the cookie jar: reads come from its view of this document's
    // non-HttpOnly cookies; writes go to it (it applies the cookie rules), with the view updated
    // optimistically so a write is visible to the next read.
    get cookie() { return tg.cookieGet(); }
    set cookie(v) {
      const str = String(v);
      tg.hostEvent('cookie', str);
      const first = str.split(';')[0];
      const eq = first.indexOf('=');
      const name = (eq < 0 ? '' : first.slice(0, eq)).trim(), value = (eq < 0 ? first : first.slice(eq + 1)).trim();
      const attrs = str.toLowerCase();
      const expired = /max-age\s*=\s*(-\d+|0)\b/.test(attrs) || (/expires\s*=([^;]+)/.exec(attrs) && Date.parse(/expires\s*=([^;]+)/.exec(attrs)[1]) < Date.now());
      const jar = tg.cookieGet().split(';').map((c) => c.trim()).filter(Boolean).filter((c) => c.split('=')[0].trim() !== name);
      if (!expired && !/;\s*httponly/.test(attrs)) jar.push(name ? `${name}=${value}` : value);
      tg.cookieSetLocal(jar.join('; '));
    }
    get referrer() { return ''; }
    get visibilityState() { return 'visible'; }
    get hidden() { return false; }
    hasFocus() { return true; }
    get characterSet() { return 'UTF-8'; }
    get charset() { return 'UTF-8'; }
    get contentType() { return 'text/html'; }
    get compatMode() { return 'CSS1Compat'; }
    get domain() { return location.hostname; }
    get documentURI() { return location.href; }
    get activeElement() { return this.body; }
    get scrollingElement() { return this.documentElement; }
    get scripts() { return this.querySelectorAll('script'); }
    get images() { return this.querySelectorAll('img'); }
    get links() { return this.querySelectorAll('a[href], area[href]'); }
    get forms() { return this.querySelectorAll('form'); }
    get URL() { return location.href; }
    get location() { return location; }
    get defaultView() { return global; }
    getElementById(id) { return wrap(tg.byId(String(id))); }
    querySelector(sel) { return wrap(tg.query(-1, String(sel))[0] ?? -1); }
    querySelectorAll(sel) { return toList(tg.query(-1, String(sel))); }
    getElementsByTagName(t) { return this.querySelectorAll(t); }
    getElementsByClassName(c) { return this.documentElement.getElementsByClassName(c); }
    createElement(tag) { return wrap(tg.create(String(tag))); }
    createTextNode(text) { return wrap(tg.createText(String(text))); }
    createDocumentFragment() { return new DocumentFragment(); }
    createEvent() { return new Event(''); }
  }

  class UIEvent extends Event {}
  class MouseEvent extends UIEvent {
    constructor(type, init = {}) {
      super(type, init);
      this.clientX = init.clientX ?? 0; this.clientY = init.clientY ?? 0; this.button = init.button ?? 0;
    }
  }
  class KeyboardEvent extends UIEvent {
    constructor(type, init = {}) { super(type, init); this.key = init.key ?? ''; this.code = init.code ?? ''; }
  }
  class DOMException extends Error {
    constructor(message = '', name = 'Error') { super(message); this.name = name; }
  }

  // ---- timers (host polls nothing: it asks nextTimer() and schedules a single wakeup) ------
  const timers = new Map();
  let nextTimerId = 1;
  function addTimer(fn, delay, args, repeat) {
    const id = nextTimerId++;
    const ms = Math.max(0, Number(delay) || 0);
    timers.set(id, { fn, args, due: tg.now() + ms, interval: repeat ? Math.max(ms, 4) : 0 });
    return id;
  }
  function runTimers() {
    const now = tg.now();
    const due = [...timers.entries()].filter(([, t]) => t.due <= now).sort((a, b) => a[1].due - b[1].due);
    for (const [id, t] of due) {
      if (!timers.has(id)) continue;
      if (t.interval) t.due = now + t.interval; else timers.delete(id);
      try {
        if (typeof t.fn === 'function') t.fn(...t.args); else (0, eval)(String(t.fn));
      } catch (e) {
        tg.log('error', 'Uncaught ' + (e && e.stack ? e.stack : String(e)));
      }
    }
    return false;
  }
  function nextTimer() {
    let min = Infinity;
    for (const t of timers.values()) min = Math.min(min, t.due);
    return min === Infinity ? -1 : Math.max(0, min - tg.now());
  }

  // ---- globals ------------------------------------------------------------------------------
  const document = wrap(tg.documentId());
  let readyState = 'loading';
  let currentScript = null; // set by the host around each document script
  const fmt = (args) => args.map((a) => {
    if (typeof a === 'string') return a;
    if (a instanceof Error) return a.stack || String(a);
    try { return JSON.stringify(a) ?? String(a); } catch { return String(a); }
  }).join(' ');
  const console = {};
  for (const level of ['log', 'info', 'warn', 'error', 'debug']) console[level] = (...a) => tg.log(level, fmt(a));
  console.trace = (...a) => tg.log('info', fmt(a) + '\n' + (new Error().stack || '').split('\n').slice(2).join('\n'));
  console.assert = (cond, ...a) => { if (!cond) tg.log('error', 'Assertion failed' + (a.length ? ': ' + fmt(a) : '')); };
  console.dir = console.dirxml = console.table = (...a) => tg.log('log', fmt(a));
  console.group = console.groupCollapsed = (...a) => { if (a.length) tg.log('log', fmt(a)); };
  console.groupEnd = console.clear = () => {};
  const consoleCounts = new Map(), consoleTimers = new Map();
  console.count = (label = 'default') => { const n = (consoleCounts.get(label) || 0) + 1; consoleCounts.set(label, n); tg.log('log', `${label}: ${n}`); };
  console.countReset = (label = 'default') => { consoleCounts.delete(label); };
  console.time = (label = 'default') => { consoleTimers.set(label, tg.now()); };
  console.timeLog = (label = 'default', ...a) => { const t = consoleTimers.get(label); if (t !== undefined) tg.log('log', `${label}: ${(tg.now() - t).toFixed(3)} ms ${fmt(a)}`); };
  console.timeEnd = (label = 'default') => { console.timeLog(label); consoleTimers.delete(label); };

  let urlOverride = null; // history.pushState/replaceState (same-origin only)
  const pageUrl = () => urlOverride ?? tg.url();
  // location: fragment-only changes are same-document (URL updated, `hashchange` fired); any
  // other change asks the browser process to navigate (it applies its URL policy).
  function navigateTo(target, replace = false) {
    const next = new URL(String(target), pageUrl());
    const cur = new URL(pageUrl());
    const sameDoc = next.href.split('#')[0] === cur.href.split('#')[0] && next.hash !== '';
    if (sameDoc) {
      if (next.href === cur.href) return;
      const oldURL = cur.href;
      urlOverride = next.href;
      tg.hostEvent('url', next.href);
      addTimer(() => {
        const ev = new Event('hashchange');
        ev.oldURL = oldURL; ev.newURL = next.href;
        dispatch(global, ev);
      }, 0, [], false);
      return;
    }
    tg.hostEvent(replace ? 'navigate-replace' : 'navigate', next.href);
  }
  const urlPart = (k) => new URL(pageUrl())[k];
  const withPart = (k, v) => { const u = new URL(pageUrl()); u[k] = v; return u.href; };
  const location = Object.freeze({
    get href() { return pageUrl(); }, set href(v) { navigateTo(v); },
    get protocol() { return urlPart('protocol'); }, set protocol(v) { navigateTo(withPart('protocol', v)); },
    get host() { return urlPart('host'); }, set host(v) { navigateTo(withPart('host', v)); },
    get hostname() { return urlPart('hostname'); }, set hostname(v) { navigateTo(withPart('hostname', v)); },
    get port() { return urlPart('port'); }, set port(v) { navigateTo(withPart('port', v)); },
    get pathname() { return urlPart('pathname'); }, set pathname(v) { navigateTo(withPart('pathname', v)); },
    get search() { return urlPart('search'); }, set search(v) { navigateTo(withPart('search', v)); },
    get hash() { return urlPart('hash'); }, set hash(v) { const h = String(v); navigateTo(withPart('hash', h.startsWith('#') ? h : '#' + h)); },
    get origin() { return urlPart('origin'); },
    assign(u) { navigateTo(u); }, replace(u) { navigateTo(u, true); }, reload() { tg.hostEvent('navigate-replace', pageUrl()); },
    get ancestorOrigins() { return []; },
    toString() { return pageUrl(); },
  });

  const URL_FIELDS = ['href', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin'];
  class URLSearchParams {
    constructor(init = '') {
      this._p = [];
      const s = String(init).replace(/^\?/, '');
      if (s) for (const pair of s.split('&')) {
        const i = pair.indexOf('=');
        const dec = (x) => decodeURIComponent(x.replace(/\+/g, ' '));
        this._p.push(i < 0 ? [dec(pair), ''] : [dec(pair.slice(0, i)), dec(pair.slice(i + 1))]);
      }
    }
    get(k) { const e = this._p.find(([a]) => a === k); return e ? e[1] : null; }
    getAll(k) { return this._p.filter(([a]) => a === k).map(([, v]) => v); }
    has(k) { return this._p.some(([a]) => a === k); }
    set(k, v) { this.delete(k); this._p.push([String(k), String(v)]);  this._owner?._paramsChanged(); }
    append(k, v) { this._p.push([String(k), String(v)]);  this._owner?._paramsChanged(); }
    delete(k) { this._p = this._p.filter(([a]) => a !== k);  this._owner?._paramsChanged(); }
    forEach(cb) { for (const [k, v] of this._p) cb(v, k, this); }
    entries() { return this._p.map((e) => e.slice())[Symbol.iterator](); }
    keys() { return this._p.map(([k]) => k)[Symbol.iterator](); }
    values() { return this._p.map(([, v]) => v)[Symbol.iterator](); }
    sort() { this._p.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));  this._owner?._paramsChanged(); }
    get size() { return this._p.length; }
    [Symbol.iterator]() { return this.entries(); }
    toString() {
      // application/x-www-form-urlencoded serializer: space -> '+', and !'()~ percent-encoded.
      const enc = (x) => encodeURIComponent(x).replace(/[!'()~]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase()).replace(/%20/g, '+');
      return this._p.map(([k, v]) => enc(k) + '=' + enc(v)).join('&');
    }
  }
  // Mutable URL: setters go through the native WHATWG setters; searchParams stays linked.
  class URL {
    #parts;
    #params;
    constructor(url, base) {
      this.#parts = tg.urlParse(String(url), base === undefined ? null : String(base));
      this.#params = new URLSearchParams(this.#parts[8]);
      this.#params._owner = this;
    }
    #set(field, value) {
      this.#parts = tg.urlSet(this.#parts[0], field, String(value));
      if (field !== 'hash') { this.#params._p = new URLSearchParams(this.#parts[8])._p; }
    }
    get href() { return this.#parts[0]; }
    set href(v) { this.#set('href', v); }
    get protocol() { return this.#parts[1]; }
    set protocol(v) { this.#set('protocol', v); }
    get username() { return this.#parts[2]; }
    set username(v) { this.#set('username', v); }
    get password() { return this.#parts[3]; }
    set password(v) { this.#set('password', v); }
    get host() { return this.#parts[4]; }
    set host(v) { this.#set('host', v); }
    get hostname() { return this.#parts[5]; }
    set hostname(v) { this.#set('hostname', v); }
    get port() { return this.#parts[6]; }
    set port(v) { this.#set('port', v); }
    get pathname() { return this.#parts[7]; }
    set pathname(v) { this.#set('pathname', v); }
    get search() { return this.#parts[8]; }
    set search(v) { this.#set('search', v); }
    get hash() { return this.#parts[9]; }
    set hash(v) { this.#set('hash', v); }
    get origin() { return this.#parts[10]; }
    get searchParams() { return this.#params; }
    _paramsChanged() { const q = this.#params.toString(); this.#set('search', q); }
    toString() { return this.href; }
    toJSON() { return this.href; }
    static canParse(url, base) { try { new URL(url, base); return true; } catch { return false; } }
    static parse(url, base) { try { return new URL(url, base); } catch { return null; } }
  }


  // ---- viewport + media queries ----
  // A phone: touch only (no hover, coarse pointer), standalone browser display mode.
  const vp = () => tg.viewport(); // [cssWidth, cssHeight, devicePixelRatio, dark]
  function cssLength(v) {
    const m = /^(-?[\d.]+)(px|em|rem)?$/.exec(v.trim());
    if (!m) return NaN;
    return parseFloat(m[1]) * (m[2] === 'em' || m[2] === 'rem' ? 16 : 1);
  }
  function resolution(v) {
    const m = /^([\d.]+)(dppx|x|dpi|dpcm)?$/.exec(v.trim());
    if (!m) return NaN;
    const n = parseFloat(m[1]);
    return m[2] === 'dpi' ? n / 96 : m[2] === 'dpcm' ? n * 2.54 / 96 : n;
  }
  function mediaFeature(feature) {
    const [w, h, dpr, dark] = vp();
    const m = /^\(\s*([a-z-]+)\s*(?::\s*([^)]+?))?\s*\)$/i.exec(feature.trim());
    if (!m) return false;
    let name = m[1].toLowerCase();
    const value = m[2] === undefined ? null : m[2].trim().toLowerCase();
    name = name.replace(/^-webkit-/, '');
    const range = (actual, parse) => {
      if (value === null) return actual > 0;
      const want = parse(value);
      if (Number.isNaN(want)) return false;
      if (name.startsWith('min-')) return actual >= want;
      if (name.startsWith('max-')) return actual <= want;
      return actual === want;
    };
    const base = name.replace(/^(min|max)-/, '');
    switch (base) {
      case 'width': case 'device-width': return range(w, cssLength);
      case 'height': case 'device-height': return range(h, cssLength);
      case 'aspect-ratio': case 'device-aspect-ratio': return range(w / h, (v) => { const [a, b] = v.split('/').map(Number); return a / (b || 1); });
      case 'resolution': return range(dpr, resolution);
      case 'device-pixel-ratio': return range(dpr, Number);
      case 'orientation': return value === (h >= w ? 'portrait' : 'landscape');
      case 'prefers-color-scheme': return value === (dark ? 'dark' : 'light');
      case 'prefers-reduced-motion': case 'prefers-reduced-transparency': case 'prefers-contrast': return value === 'no-preference';
      case 'forced-colors': case 'inverted-colors': return value === 'none';
      case 'hover': case 'any-hover': return value === null ? false : value === 'none';
      case 'pointer': case 'any-pointer': return value === null ? true : value === 'coarse';
      case 'display-mode': return value === 'browser';
      case 'color': return value === null ? true : range(8, Number);
      case 'scripting': return value === null || value === 'enabled';
      case 'update': return value === null || value === 'fast';
      default: return false; // unknown features never match (per spec)
    }
  }
  function mediaMatches(query) {
    return String(query).split(',').some((q) => {
      let s = q.trim().toLowerCase();
      if (!s) return false;
      let negate = false;
      if (s.startsWith('not ')) { negate = true; s = s.slice(4); }
      else if (s.startsWith('only ')) s = s.slice(5);
      const parts = s.split(/\s+and\s+/);
      let ok = true;
      for (const part of parts) {
        const p = part.trim();
        if (p === 'all' || p === 'screen') continue;
        if (p === 'print' || p === 'speech' || p === 'tv') { ok = false; continue; }
        if (p.startsWith('(')) { if (!mediaFeature(p)) ok = false; continue; }
        ok = false; // unknown media type
      }
      return negate ? !ok : ok;
    });
  }
  class MediaQueryList extends EventTarget {
    constructor(q) { super(); this.media = String(q); this.onchange = null; }
    get matches() { return mediaMatches(this.media); }
    addListener(fn) { this.addEventListener('change', fn); }
    removeListener(fn) { this.removeEventListener('change', fn); }
  }

  // CSS.supports(property, value) / CSS.supports(conditionText), answered by Stylo's parser.
  function cssSupportsCondition(text) {
    let t = String(text).trim();
    const split = (op) => { // top-level " and " / " or " (outside parentheses)
      let depth = 0;
      for (let i = 0; i < t.length; i++) {
        const c = t[i];
        if (c === '(') depth++; else if (c === ')') depth--;
        else if (depth === 0 && t.startsWith(` ${op} `, i)) return [t.slice(0, i), t.slice(i + op.length + 2)];
      }
      return null;
    };
    let parts;
    if ((parts = split('or'))) return cssSupportsCondition(parts[0]) || cssSupportsCondition(parts[1]);
    if ((parts = split('and'))) return cssSupportsCondition(parts[0]) && cssSupportsCondition(parts[1]);
    if (/^not\s/i.test(t)) return !cssSupportsCondition(t.replace(/^not\s+/i, ''));
    const sel = /^selector\((.*)\)$/is.exec(t);
    if (sel) { try { tg.query(-1, sel[1]); return true; } catch { return false; } }
    if (t.startsWith('(') && t.endsWith(')')) t = t.slice(1, -1).trim();
    if (t.startsWith('(')) return cssSupportsCondition(t);
    return t.includes(':') && tg.cssSupports(t);
  }
  // window.screen and screen.orientation are EventTargets (change events) with live geometry.
  class ScreenOrientation extends EventTarget {
    get type() { const [w, h] = vp(); return h >= w ? 'portrait-primary' : 'landscape-primary'; }
    get angle() { return 0; }
    lock() { return Promise.reject(new DOMException('Orientation lock is not supported', 'NotSupportedError')); }
    unlock() {}
  }
  class Screen extends EventTarget {
    constructor() { super(); this.orientation = new ScreenOrientation(); }
    get width() { return vp()[0]; } get height() { return vp()[1]; }
    get availWidth() { return vp()[0]; } get availHeight() { return vp()[1]; }
    get colorDepth() { return 24; } get pixelDepth() { return 24; }
  }
  const screenObject = new Screen();
  const CSS = {
    escape: (s) => String(s).replace(/[^a-zA-Z0-9_ -￿-]/g, (c) => '\\' + c),
    supports: (a, b) => (b === undefined ? cssSupportsCondition(a) : tg.cssSupports(`${a}: ${b}`)),
  };
  /*@WEB_APIS@*/
  Object.setPrototypeOf(global, EventTarget.prototype);
  const defs = {
    window: global, self: global, document, console, location, CSS,
    navigator: Object.freeze({
      userAgent: 'Mozilla/5.0 (Linux; Android) TangentEngine/0.1 (experimental)', // = the network broker's UA
      appName: 'Netscape', appVersion: '5.0 (Linux; Android)', vendor: '', platform: 'Linux armv8l', product: 'Gecko',
      language: 'en-US', languages: Object.freeze(['en-US']),
      onLine: true, // pages are fetched through the broker, so we are online
      cookieEnabled: false, // no cookie jar yet (SECURITY.md)
      maxTouchPoints: 5, hardwareConcurrency: 4, doNotTrack: null, webdriver: false,
    }),
    matchMedia: (q) => new MediaQueryList(q), MediaQueryList,
    get innerWidth() { return vp()[0]; }, get innerHeight() { return vp()[1]; },
    get outerWidth() { return vp()[0]; }, get outerHeight() { return vp()[1]; },
    get devicePixelRatio() { return vp()[2]; },
    get screen() { return screenObject; },
    performance: Object.freeze({ now: () => tg.now() }),
    setTimeout: (fn, d, ...a) => addTimer(fn, d, a, false),
    setInterval: (fn, d, ...a) => addTimer(fn, d, a, true),
    clearTimeout: (id) => { timers.delete(id); },
    clearInterval: (id) => { timers.delete(id); },
    requestAnimationFrame: (fn) => addTimer(() => fn(tg.now()), 16, [], false),
    cancelAnimationFrame: (id) => { timers.delete(id); },
    alert: (m) => tg.log('info', 'alert: ' + String(m)),
    URL, URLSearchParams,
    Node, NodeList, HTMLCollection, Element, Text, Comment, CharacterData, Document, HTMLDocument: Document,
    DocumentFragment, EventTarget, Event, CustomEvent, UIEvent, MouseEvent, KeyboardEvent, DOMException, DOMTokenList,
  };
  // Copy descriptors, not values: getters (innerWidth, devicePixelRatio, …) must stay live.
  for (const [k, d] of Object.entries({ ...Object.getOwnPropertyDescriptors(defs), ...Object.getOwnPropertyDescriptors(webDefs) })) {
    Object.defineProperty(global, k, d.get
      ? { get: d.get, configurable: true, enumerable: false }
      : { value: d.value, writable: true, configurable: true, enumerable: false });
  }

  // Host hooks: called only by the engine, never reachable from page script.
  for (const s of document.querySelectorAll('script')) startedScripts.add(s); // the host runs these
  return Object.freeze({
    ...webHooks,
    dispatch(id, type) {
      const target = wrap(id);
      if (!target) return false;
      const ev = new MouseEvent(type, { bubbles: true, cancelable: true });
      dispatch(target, ev);
      return ev.defaultPrevented;
    },
    setCurrentScript(id) {
      currentScript = id < 0 ? null : wrap(id);
      return false;
    },
    lifecycle(name) {
      if (name === 'DOMContentLoaded') {
        readyState = 'interactive';
        dispatch(document, new Event('DOMContentLoaded', { bubbles: true }));
      } else if (name === 'load') {
        readyState = 'complete';
        invoke(global, new Event('load'));
      }
      return false;
    },
    nextTimer,
    runTimers,
  });
});
