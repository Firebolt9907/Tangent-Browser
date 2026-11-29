  // ==== Web platform APIs (spliced into prelude.js at /*@WEB_APIS@*/) ==========================
  // Everything client-rendered sites need beyond the core DOM: element classes, script insertion,
  // network (fetch/XHR through the host broker), encoding, storage, history, messaging, observers,
  // layout queries, custom elements. Each API is either real or absent — no fake success.

  // ---- element classes ----------------------------------------------------------------------
  class HTMLElement extends Element {
    get title() { return this.getAttribute('title') ?? ''; }
    set title(v) { this.setAttribute('title', v); }
    focus() { activeElement = this; }
    blur() { if (activeElement === this) activeElement = null; }
    get offsetParent() { return document.body; }
    get offsetWidth() { return Math.round(tg.rect(this[ID])[2]); }
    get offsetHeight() { return Math.round(tg.rect(this[ID])[3]); }
    get offsetLeft() { return Math.round(tg.rect(this[ID])[0] + tg.viewportScroll()[0]); }
    get offsetTop() { return Math.round(tg.rect(this[ID])[1] + tg.viewportScroll()[1]); }
    get tabIndex() { const v = parseInt(this.getAttribute('tabindex'), 10); return Number.isNaN(v) ? -1 : v; }
    set tabIndex(v) { this.setAttribute('tabindex', String(v)); }
    get draggable() { return this.getAttribute('draggable') === 'true'; }
    get contentEditable() { return this.getAttribute('contenteditable') ?? 'inherit'; }
    get isContentEditable() { return this.hasAttribute('contenteditable'); }
  }
  const htmlClass = (name, base = HTMLElement, extra = {}) => {
    const C = { [name]: class extends base {} }[name];
    for (const [k, d] of Object.entries(Object.getOwnPropertyDescriptors(extra))) Object.defineProperty(C.prototype, k, d);
    return C;
  };
  const HTMLMediaElement = htmlClass('HTMLMediaElement', HTMLElement, {
    play() { return Promise.reject(new DOMException('Media playback is not supported yet', 'NotSupportedError')); },
    pause() {}, load() {}, canPlayType() { return ''; },
    get paused() { return true; }, get currentTime() { return 0; }, set currentTime(_v) {},
    get duration() { return NaN; }, get muted() { return this.hasAttribute('muted'); }, set muted(v) { this.toggleAttribute('muted', !!v); },
  });
  const formValue = {
    get value() { return this.getAttribute('value') ?? ''; }, set value(v) { this.setAttribute('value', v); },
    get form() { return this.closest('form'); }, checkValidity() { return true; }, reportValidity() { return true; }, setCustomValidity() {},
    select() {}, setSelectionRange() {},
  };
  const HTMLTemplateElement = htmlClass('HTMLTemplateElement', HTMLElement, {
    // Template contents are parsed as children here (no separate template document).
    get content() { const f = new DocumentFragment(); for (const c of this.childNodes) f.appendChild(c.cloneNode(true)); return f; },
  });
  const elementClasses = {
    a: htmlClass('HTMLAnchorElement'), area: htmlClass('HTMLAreaElement'), audio: htmlClass('HTMLAudioElement', HTMLMediaElement),
    body: htmlClass('HTMLBodyElement'), br: htmlClass('HTMLBRElement'), button: htmlClass('HTMLButtonElement', HTMLElement, formValue),
    canvas: htmlClass('HTMLCanvasElement', HTMLElement, {
      getContext() { return null; }, // no canvas rendering yet: callers must handle null, as the spec allows
      toDataURL() { return 'data:,'; }, get width() { return Number(this.getAttribute('width') ?? 300); }, get height() { return Number(this.getAttribute('height') ?? 150); },
    }),
    dialog: htmlClass('HTMLDialogElement', HTMLElement, {
      get open() { return this.hasAttribute('open'); }, show() { this.setAttribute('open', ''); },
      showModal() { this.setAttribute('open', ''); }, close() { this.removeAttribute('open'); },
    }),
    div: htmlClass('HTMLDivElement'), dl: htmlClass('HTMLDListElement'), embed: htmlClass('HTMLEmbedElement'),
    fieldset: htmlClass('HTMLFieldSetElement'),
    form: htmlClass('HTMLFormElement', HTMLElement, {
      get elements() { return this.querySelectorAll('input, select, textarea, button'); },
      submit() { tg.log('warn', 'form.submit() is not supported by the Tangent engine yet'); }, reset() {},
      requestSubmit() { this.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })); },
    }),
    h1: htmlClass('HTMLHeadingElement'), head: htmlClass('HTMLHeadElement'), hr: htmlClass('HTMLHRElement'), html: htmlClass('HTMLHtmlElement'),
    iframe: htmlClass('HTMLIFrameElement', HTMLElement, {
      // The frame's own realm (same-origin frames are scriptable; cross-origin access throws).
      get contentWindow() { return tg.frameWindow(this[ID]); },
      get contentDocument() { const w = this.contentWindow; try { return w ? w.document : null; } catch { return null; } },
    }),
    img: htmlClass('HTMLImageElement', HTMLElement, {
      get complete() { return true; }, get naturalWidth() { return 0; }, get naturalHeight() { return 0; },
      get alt() { return this.getAttribute('alt') ?? ''; }, set alt(v) { this.setAttribute('alt', v); },
      get width() { return this.offsetWidth; }, get height() { return this.offsetHeight; },
      decode() { return Promise.resolve(); },
    }),
    input: htmlClass('HTMLInputElement', HTMLElement, {
      ...Object.getOwnPropertyDescriptors(formValue),
      // Live value/checked (dirty state) separate from the default (the attribute), as in browsers.
      get value() { return this._value ?? this.getAttribute('value') ?? ''; }, set value(v) { this._value = v == null ? '' : String(v); },
      get defaultValue() { return this.getAttribute('value') ?? ''; }, set defaultValue(v) { this.setAttribute('value', v); },
      get checked() { return this._checked ?? this.hasAttribute('checked'); }, set checked(v) { this._checked = !!v; },
      get defaultChecked() { return this.hasAttribute('checked'); }, set defaultChecked(v) { this.toggleAttribute('checked', !!v); },
      get type() { return (this.getAttribute('type') || 'text').toLowerCase(); }, set type(v) { this.setAttribute('type', v); },
      get files() { return null; },
    }),
    label: htmlClass('HTMLLabelElement'), li: htmlClass('HTMLLIElement'), link: htmlClass('HTMLLinkElement'),
    meta: htmlClass('HTMLMetaElement', HTMLElement, { get content() { return this.getAttribute('content') ?? ''; } }),
    nav: HTMLElement, object: htmlClass('HTMLObjectElement'), ol: htmlClass('HTMLOListElement'),
    option: htmlClass('HTMLOptionElement', HTMLElement, {
      get value() { return this.getAttribute('value') ?? this.text; }, set value(v) { this.setAttribute('value', v); },
      get text() { return this.textContent.replace(/\s+/g, ' ').trim(); }, set text(v) { this.textContent = v; },
      get label() { return this.getAttribute('label') ?? this.text; },
      get selected() { return this._selected ?? this.hasAttribute('selected'); }, set selected(v) { this._selected = !!v; },
      get defaultSelected() { return this.hasAttribute('selected'); }, set defaultSelected(v) { this.toggleAttribute('selected', !!v); },
      get disabled() { return this.hasAttribute('disabled'); }, set disabled(v) { this.toggleAttribute('disabled', !!v); },
      get index() { const s = this.closest('select'); return s ? s.options.indexOf(this) : 0; },
      get form() { return this.closest('form'); },
    }),
    p: htmlClass('HTMLParagraphElement'),
    picture: htmlClass('HTMLPictureElement'), pre: htmlClass('HTMLPreElement'), script: htmlClass('HTMLScriptElement', HTMLElement, {
      get text() { return this.textContent; }, set text(v) { this.textContent = v; },
    }),
    select: htmlClass('HTMLSelectElement', HTMLElement, {
      get options() { return this.querySelectorAll('option'); },
      get length() { return this.options.length; },
      get selectedOptions() { return this.options.filter((o) => o.selected); },
      get selectedIndex() { const o = this.options; const i = o.findIndex((x) => x.selected); return i >= 0 ? i : (this.multiple || !o.length ? -1 : 0); },
      set selectedIndex(i) { this.options.forEach((o, j) => { o.selected = j === Number(i); }); },
      get value() { const o = this.options[this.selectedIndex]; return o ? o.value : ''; },
      set value(v) { let hit = false; for (const o of this.options) { o.selected = !hit && o.value === String(v); hit ||= o.selected; } },
      get type() { return this.multiple ? 'select-multiple' : 'select-one'; },
      add(opt, before) { this.insertBefore(opt, typeof before === 'number' ? this.options[before] ?? null : before ?? null); },
      remove(i) { if (i === undefined) Element.prototype.remove.call(this); else this.options[i]?.remove(); },
      item(i) { return this.options[i] ?? null; },
      get form() { return this.closest('form'); }, checkValidity() { return true; }, reportValidity() { return true; }, setCustomValidity() {},
    }),
    slot: htmlClass('HTMLSlotElement', HTMLElement, { assignedNodes() { return []; }, assignedElements() { return []; } }),
    source: htmlClass('HTMLSourceElement'), span: htmlClass('HTMLSpanElement'), style: htmlClass('HTMLStyleElement', HTMLElement, { get sheet() { return sheetFor(this); } }),
    table: htmlClass('HTMLTableElement'), tbody: htmlClass('HTMLTableSectionElement'), td: htmlClass('HTMLTableCellElement'),
    template: HTMLTemplateElement, textarea: htmlClass('HTMLTextAreaElement', HTMLElement, {
      ...Object.getOwnPropertyDescriptors(formValue),
      get value() { return this._value ?? this.textContent; }, set value(v) { this._value = v == null ? '' : String(v); },
      get defaultValue() { return this.textContent; }, set defaultValue(v) { this.textContent = v; },
    }),
    title: htmlClass('HTMLTitleElement'), tr: htmlClass('HTMLTableRowElement'), ul: htmlClass('HTMLUListElement'),
    video: htmlClass('HTMLVideoElement', HTMLMediaElement), unknown: htmlClass('HTMLUnknownElement'),
  };
  for (const h of ['h2', 'h3', 'h4', 'h5', 'h6']) elementClasses[h] = elementClasses.h1;
  for (const t of ['thead', 'tfoot']) elementClasses[t] = elementClasses.tbody;
  elementClasses.th = elementClasses.td;
  class SVGElement extends Element {
    get ownerSVGElement() { return this.closest('svg'); }
    get className() { return { baseVal: this.getAttribute('class') ?? '', animVal: this.getAttribute('class') ?? '' }; }
    set className(v) { this.setAttribute('class', String(v)); }
    getBBox() { const r = tg.rect(this[ID]); return { x: 0, y: 0, width: r[2], height: r[3] }; }
  }
  class SVGGraphicsElement extends SVGElement {}
  class SVGSVGElement extends SVGGraphicsElement {}
  const HTML_NS = 'http://www.w3.org/1999/xhtml', SVG_NS = 'http://www.w3.org/2000/svg';
  function elementClass(id) {
    const ns = tg.ns(id);
    const name = tg.tag(id);
    if (ns === SVG_NS) return name === 'svg' ? SVGSVGElement : SVGGraphicsElement;
    if (ns !== HTML_NS) return Element;
    const lower = name.toLowerCase();
    // Custom elements wrap as HTMLElement until upgraded (on define() or when connected).
    return elementClasses[lower] ?? HTMLElement;
  }

  // ---- DOM additions ------------------------------------------------------------------------
  const nodeExtras = {
    cloneNode(deep = false) {
      if (this instanceof DocumentFragment) { const f = new DocumentFragment(); if (deep) for (const c of this.childNodes) f.appendChild(c.cloneNode(true)); upgradeDefined(f); return f; }
      const c = wrap(tg.clone(this[ID], !!deep));
      if (c && startedScripts.has(this)) startedScripts.add(c); // a clone keeps "already started"
      upgradeDefined(c);
      return c;
    },
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; },
    isEqualNode(o) { return !!o && o.nodeType === this.nodeType && (this instanceof Element ? this.outerHTML === o.outerHTML : this.textContent === o.textContent); },
    isSameNode(o) { return o === this; },
    compareDocumentPosition(other) {
      if (other === this) return 0;
      if (this.contains(other)) return 20; // CONTAINED_BY | FOLLOWING
      if (other.contains(this)) return 10; // CONTAINS | PRECEDING
      const all = document.querySelectorAll('*');
      const a = all.indexOf(this instanceof Element ? this : this.parentElement), b = all.indexOf(other instanceof Element ? other : other.parentElement);
      if (a < 0 || b < 0) return 1 | 32; // DISCONNECTED | IMPLEMENTATION_SPECIFIC
      return a < b ? 4 : 2;
    },
    get baseURI() { return pageUrl(); },
    get namespaceURI() { return this instanceof Element ? tg.ns(this[ID]) || null : null; },
    replaceWith(...nodes) { const p = this.parentNode; if (!p) return; const next = this.nextSibling; this.remove(); for (const n of nodes) p.insertBefore(typeof n === 'string' ? document.createTextNode(n) : n, next); },
    before(...nodes) { const p = this.parentNode; if (p) for (const n of nodes) p.insertBefore(typeof n === 'string' ? document.createTextNode(n) : n, this); },
    after(...nodes) { const p = this.parentNode; if (!p) return; const next = this.nextSibling; for (const n of nodes) p.insertBefore(typeof n === 'string' ? document.createTextNode(n) : n, next); },
    replaceChildren(...nodes) { for (const c of this.childNodes) this.removeChild(c); this.append(...nodes); },
  };
  for (const [k, d] of Object.entries(Object.getOwnPropertyDescriptors(nodeExtras))) Object.defineProperty(Node.prototype, k, { ...d, configurable: true });
  const elementExtras = {
    insertAdjacentElement(where, el) {
      switch (String(where).toLowerCase()) {
        case 'beforebegin': return this.parentNode ? this.parentNode.insertBefore(el, this) : null;
        case 'afterbegin': return this.insertBefore(el, this.firstChild);
        case 'beforeend': return this.appendChild(el);
        case 'afterend': return this.parentNode ? this.parentNode.insertBefore(el, this.nextSibling) : null;
        default: throw new DOMException('Invalid position', 'SyntaxError');
      }
    },
    insertAdjacentHTML(where, html) {
      const holder = document.createElement('div');
      holder.innerHTML = html;
      const f = new DocumentFragment();
      for (const c of holder.childNodes) f.appendChild(c);
      const w = String(where).toLowerCase();
      if (w === 'beforebegin') this.parentNode?.insertBefore(f, this);
      else if (w === 'afterbegin') this.insertBefore(f, this.firstChild);
      else if (w === 'beforeend') this.appendChild(f);
      else if (w === 'afterend') this.parentNode?.insertBefore(f, this.nextSibling);
      else throw new DOMException('Invalid position', 'SyntaxError');
    },
    insertAdjacentText(where, text) { this.insertAdjacentElement(where, document.createTextNode(text)); },
    getAttributeNS(_ns, localName) { return this.getAttribute(localName); },
    setAttributeNS(_ns, n, v) { this.setAttribute(n, v); },
    removeAttributeNS(_ns, n) { this.removeAttribute(n); },
    hasAttributeNS(_ns, n) { return this.hasAttribute(n); },
    getBoundingClientRect() { const [x, y, w, h] = tg.rect(this[ID]); return new DOMRect(x, y, w, h); },
    getClientRects() { return [this.getBoundingClientRect()]; },
    get clientWidth() { return Math.round(tg.rect(this[ID])[2]); },
    get clientHeight() { return Math.round(tg.rect(this[ID])[3]); },
    get clientTop() { return 0; }, get clientLeft() { return 0; },
    get scrollWidth() { return this.clientWidth; }, get scrollHeight() { return this.clientHeight; },
    get scrollTop() { return this === document.documentElement || this === document.body ? tg.viewportScroll()[1] : 0; }, set scrollTop(_v) {},
    get scrollLeft() { return this === document.documentElement || this === document.body ? tg.viewportScroll()[0] : 0; }, set scrollLeft(_v) {},
    scrollIntoView() {}, scrollTo() {}, scrollBy() {},
    attachShadow(init = {}) {
      // No shadow trees in the layout engine yet: a shadow root is the host's light DOM, so
      // components still render (encapsulation and <slot> distribution are not implemented).
      const root = this;
      if (init.mode === 'open') Object.defineProperty(this, 'shadowRoot', { value: root, configurable: true });
      return root;
    },
    animate() { return { finished: Promise.resolve(), cancel() {}, play() {}, pause() {}, onfinish: null }; },
    getAnimations() { return []; },
    get part() { return new DOMTokenList(this); },
    get slot() { return this.getAttribute('slot') ?? ''; },
  };
  for (const [k, d] of Object.entries(Object.getOwnPropertyDescriptors(elementExtras))) Object.defineProperty(Element.prototype, k, { ...d, configurable: true });
  Object.defineProperty(Element.prototype, 'shadowRoot', { get() { return null; }, configurable: true });
  class DOMRect {
    constructor(x = 0, y = 0, width = 0, height = 0) { Object.assign(this, { x, y, width, height }); }
    get top() { return Math.min(this.y, this.y + this.height); } get left() { return Math.min(this.x, this.x + this.width); }
    get bottom() { return Math.max(this.y, this.y + this.height); } get right() { return Math.max(this.x, this.x + this.width); }
    toJSON() { const { x, y, width, height, top, left, bottom, right } = this; return { x, y, width, height, top, left, bottom, right }; }
  }
  let activeElement = null;
  const documentExtras = {
    createElementNS(ns, qname) {
      if (ns === HTML_NS || ns == null) return this.createElement(String(qname));
      return wrap(tg.createNS(String(ns), String(qname)));
    },
    createComment(text) { return wrap(tg.createComment(String(text))); },
    importNode(node, deep) { return node.cloneNode(deep); },
    adoptNode(node) { node.remove(); return node; },
    get activeElement() { return activeElement ?? this.body; },
    get baseURI() { const b = this.querySelector('base[href]'); return b ? new URL(b.getAttribute('href'), pageUrl()).href : pageUrl(); },
    elementFromPoint(x, y) { return wrap(tg.hit(Number(x), Number(y))); },
    elementsFromPoint(x, y) { const out = []; for (let n = this.elementFromPoint(x, y); n instanceof Element; n = n.parentNode) out.push(n); return out; },
    getSelection() { return null; },
    createRange() {
      return { setStart() {}, setEnd() {}, collapse() {}, selectNode() {}, selectNodeContents() {}, getBoundingClientRect: () => new DOMRect(), getClientRects: () => [],
        createContextualFragment: (html) => { const d = document.createElement('div'); d.innerHTML = html; const f = new DocumentFragment(); for (const c of d.childNodes) f.appendChild(c); return f; } };
    },
    createTreeWalker(root, whatToShow = 0xFFFFFFFF, filter = null) {
      // Pre-order walker over the subtree (nextNode/currentNode), honouring element/text masks.
      const list = [];
      const accept = (n) => {
        const bit = n.nodeType === 1 ? 1 : n.nodeType === 3 ? 4 : n.nodeType === 8 ? 128 : 0;
        if (!(whatToShow & bit)) return false;
        const f = typeof filter === 'function' ? filter : filter && filter.acceptNode;
        return !f || f.call(filter, n) === 1;
      };
      (function walk(n) { for (const c of n.childNodes) { if (accept(c)) list.push(c); walk(c); } })(root);
      let i = -1;
      return { root, currentNode: root, nextNode() { i++; this.currentNode = list[i] ?? this.currentNode; return list[i] ?? null; },
        previousNode() { i--; return list[i] ?? null; } };
    },
    hasStorageAccess() { return Promise.resolve(false); },
  };
  for (const [k, d] of Object.entries(Object.getOwnPropertyDescriptors(documentExtras))) Object.defineProperty(Document.prototype, k, { ...d, configurable: true });
  // DOMParser / document.implementation.createHTMLDocument: a detached html/head/body tree parsed
  // by the real HTML parser (via innerHTML), behind a Document-like object. Scripts in it never run.
  class ParsedDocument {
    constructor(html) {
      const root = document.createElement('html');
      const head = document.createElement('head'), body = document.createElement('body');
      root.appendChild(head); root.appendChild(body);
      const text = String(html ?? '');
      const headMatch = /<head[^>]*>([\s\S]*?)<\/head>/i.exec(text);
      const bodyMatch = /<body[^>]*>([\s\S]*)<\/body>/i.exec(text);
      if (headMatch) head.innerHTML = headMatch[1];
      body.innerHTML = bodyMatch ? bodyMatch[1] : (headMatch ? text.slice(headMatch.index + headMatch[0].length) : text.replace(/<!doctype[^>]*>|<\/?html[^>]*>/gi, ''));
      const t = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(text);
      Object.assign(this, { documentElement: root, head, body, _title: t ? t[1] : '' });
    }
    get title() { return this._title; }
    get nodeType() { return 9; } get nodeName() { return '#document'; }
    get childNodes() { return [this.documentElement]; } get firstChild() { return this.documentElement; }
    get children() { return [this.documentElement]; }
    querySelector(s) { return this.documentElement.matches(s) ? this.documentElement : this.documentElement.querySelector(s); }
    querySelectorAll(s) { return this.documentElement.querySelectorAll(s); }
    getElementById(id) { return this.documentElement.querySelector('#' + CSS.escape(String(id))); }
    getElementsByTagName(t) { return this.documentElement.getElementsByTagName(t); }
    getElementsByClassName(c) { return this.documentElement.getElementsByClassName(c); }
    createElement(t) { return document.createElement(t); } createTextNode(t) { return document.createTextNode(t); }
    createDocumentFragment() { return new DocumentFragment(); } importNode(n, d) { return n.cloneNode(d); } adoptNode(n) { n.remove(); return n; }
  }
  class DOMParser {
    parseFromString(str, type) {
      const t = String(type);
      if (t !== 'text/html' && t !== 'image/svg+xml' && t !== 'application/xml' && t !== 'text/xml' && t !== 'application/xhtml+xml') throw new TypeError(`Unsupported type '${t}'`);
      return new ParsedDocument(str); // XML is parsed as HTML (no XML parser yet)
    }
  }
  const implementation = {
    createHTMLDocument(title = '') { const d = new ParsedDocument(''); d._title = String(title); return d; },
    hasFeature() { return true; },
  };
  Object.defineProperty(Document.prototype, 'implementation', { get() { return implementation; }, configurable: true });
  const NodeFilter = Object.freeze({ FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3, SHOW_ALL: 0xFFFFFFFF, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128 });

  // ---- script insertion, custom elements and mutation records --------------------------------
  const startedScripts = new WeakSet();
  function nodeInserted(parent, node) {
    mutationRecord('childList', parent, { addedNodes: [node] });
    if (node.isConnected) subtreeConnected(node);
  }
  function nodeRemoved(parent, node) {
    mutationRecord('childList', parent, { removedNodes: [node] });
    if (customRegistry.size && node instanceof Element) {
      for (const el of [node, ...node.querySelectorAll('*')]) if (typeof el.disconnectedCallback === 'function') callback(el, 'disconnectedCallback');
    }
  }
  function subtreeConnected(node) {
    if (!(node instanceof Element)) return;
    const els = [node, ...node.querySelectorAll('*')];
    for (const el of els) {
      if (customRegistry.size) {
        const def = customRegistry.get(el.localName);
        if (def && !(el instanceof def)) upgrade(el, def);
        if (typeof el.connectedCallback === 'function') callback(el, 'connectedCallback');
      }
      if (el.localName === 'script') startScript(el);
    }
  }
  function startScript(el) {
    if (startedScripts.has(el)) return;
    startedScripts.add(el);
    const type = (el.getAttribute('type') || '').trim().toLowerCase();
    const isModule = type === 'module';
    if (!isModule && type && !/^(text|application)\/(x-)?(java|ecma)script$/.test(type)) return; // data block
    if (!isModule && el.hasAttribute('nomodule')) return;
    const src = el.getAttribute('src');
    if (src !== null && src.trim() === '') { queueTask(() => dispatch(el, new Event('error'))); return; }
    const abs = src !== null ? new URL(src, document.baseURI).href : null;
    if (isModule) { tg.loadModule(el[ID], abs, abs === null ? el.textContent : null); return; }
    if (abs !== null) { tg.loadScript(el[ID], abs); return; }
    const prev = currentScript;
    currentScript = el;
    try { (0, eval)(el.textContent); } catch (e) { reportError(e); } finally { currentScript = prev; }
  }
  function reportError(e) {
    tg.log('error', 'Uncaught ' + (e && e.stack ? e.stack : String(e)));
    try { dispatch(global, Object.assign(new Event('error'), { error: e, message: String(e && e.message || e) })); } catch {}
  }

  // Custom elements. Upgrades swap the wrapper's prototype: the constructor runs against the
  // existing node (the spec's "upgrade"), so identity is kept for the element itself.
  const customRegistry = new Map(); // name -> constructor
  const whenDefined = new Map();
  let upgrading = null; // node id being constructed/upgraded
  let constructingName = null;
  function customElementConstructing(ctor) {
    if (upgrading !== null) { const id = upgrading; upgrading = null; return id; }
    for (const [name, c] of customRegistry) if (c === ctor) return tg.create(name);
    return -1;
  }
  function upgrade(el, def) {
    if (el._ceUpgraded) return;
    el._ceUpgraded = true;
    upgrading = el[ID];
    try { Reflect.construct(def, []); } catch (e) { reportError(e); } finally { upgrading = null; }
    const observed = def.observedAttributes || [];
    for (const a of observed) { const v = el.getAttribute(a); if (v !== null) callback(el, 'attributeChangedCallback', a, null, v); }
  }
  // Defined custom elements are upgraded as soon as they are created by the parser (innerHTML)
  // or by cloning, connected or not (the spec's custom element reactions).
  function upgradeDefined(root) {
    if (!customRegistry.size || !(root instanceof Element || root instanceof DocumentFragment)) return;
    for (const el of root instanceof Element ? [root, ...root.querySelectorAll('*')] : root.querySelectorAll('*')) {
      const def = customRegistry.get(el.localName);
      if (def && !el._ceUpgraded) upgrade(el, def);
    }
  }
  function callback(el, name, ...args) {
    try { el[name](...args); } catch (e) { reportError(e); }
  }
  function attributeObserved(el, name) {
    if (mutationObservers.size) return true;
    const def = customRegistry.size && customRegistry.get(el.localName);
    return !!(def && (def.observedAttributes || []).includes(name));
  }
  function attributeChanged(el, name, old, value) {
    mutationRecord('attributes', el, { attributeName: name, oldValue: old });
    if (typeof el.attributeChangedCallback === 'function' && (el.constructor.observedAttributes || []).includes(name)) {
      callback(el, 'attributeChangedCallback', name, old, value);
    }
  }
  const customElements = ({ // not frozen: zone.js and polyfills patch define()
    define(name, ctor) {
      name = String(name);
      if (!/^[a-z][a-z0-9._-]*-[a-z0-9._-]*$/.test(name)) throw new DOMException(`'${name}' is not a valid custom element name`, 'SyntaxError');
      if (customRegistry.has(name)) throw new DOMException(`'${name}' has already been defined`, 'NotSupportedError');
      customRegistry.set(name, ctor);
      for (const el of document.querySelectorAll(name)) { upgrade(el, ctor); const u = wrap(el[ID]); if (u && typeof u.connectedCallback === 'function') callback(u, 'connectedCallback'); }
      const w = whenDefined.get(name); if (w) { w.resolve(ctor); whenDefined.delete(name); }
    },
    get(name) { return customRegistry.get(String(name)); },
    getName(ctor) { for (const [n, c] of customRegistry) if (c === ctor) return n; return null; },
    whenDefined(name) {
      name = String(name);
      if (customRegistry.has(name)) return Promise.resolve(customRegistry.get(name));
      let w = whenDefined.get(name);
      if (!w) { let resolve; const promise = new Promise((r) => { resolve = r; }); whenDefined.set(name, (w = { promise, resolve })); }
      return w.promise;
    },
    upgrade(root) { for (const el of [root, ...root.querySelectorAll('*')]) { const d = customRegistry.get(el.localName); if (d) upgrade(el, d); } },
  });
  // document.createElement for a defined custom element constructs it.
  const createElementBase = Document.prototype.createElement;
  Document.prototype.createElement = function (tag, opts) {
    const name = String(tag).toLowerCase();
    const def = customRegistry.get(name) || (opts && opts.is && customRegistry.get(opts.is));
    if (def) return Reflect.construct(def, []);
    return createElementBase.call(this, tag);
  };

  // MutationObserver: records from the DOM methods above, delivered in a microtask.
  const mutationObservers = new Set();
  class MutationRecord {
    constructor(type, target, extra = {}) {
      Object.assign(this, { type, target, addedNodes: [], removedNodes: [], previousSibling: null, nextSibling: null,
        attributeName: null, attributeNamespace: null, oldValue: null }, extra);
    }
  }
  function mutationRecord(type, target, extra) {
    if (!mutationObservers.size) return;
    for (const mo of mutationObservers) {
      for (const [node, opts] of mo._targets) {
        if (node !== target && !(opts.subtree && node.contains(target))) continue;
        if (type === 'childList' && !opts.childList) continue;
        if (type === 'attributes' && !(opts.attributes || opts.attributeFilter || opts.attributeOldValue)) continue;
        if (type === 'attributes' && opts.attributeFilter && !opts.attributeFilter.includes(extra.attributeName)) continue;
        if (type === 'characterData' && !(opts.characterData || opts.characterDataOldValue)) continue;
        const rec = new MutationRecord(type, target, extra);
        if (type === 'attributes' && !opts.attributeOldValue) rec.oldValue = null;
        mo._records.push(rec);
        if (!mo._scheduled) { mo._scheduled = true; queueMicrotask(() => mo._deliver()); }
        break;
      }
    }
  }
  class MutationObserver {
    constructor(cb) { this._cb = cb; this._targets = new Map(); this._records = []; this._scheduled = false; }
    observe(target, opts = {}) {
      const o = { ...opts };
      if (o.attributeOldValue || o.attributeFilter) o.attributes = o.attributes ?? true;
      if (o.characterDataOldValue) o.characterData = o.characterData ?? true;
      if (!o.childList && !o.attributes && !o.characterData) throw new TypeError("The options object must set at least one of 'attributes', 'characterData', or 'childList' to true.");
      this._targets.set(target, o);
      mutationObservers.add(this);
    }
    disconnect() { this._targets.clear(); this._records = []; mutationObservers.delete(this); }
    takeRecords() { const r = this._records; this._records = []; return r; }
    _deliver() {
      this._scheduled = false;
      const r = this.takeRecords();
      if (r.length) try { this._cb.call(this, r, this); } catch (e) { reportError(e); }
    }
  }

  // ---- encoding ------------------------------------------------------------------------------
  function utf8Encode(str) {
    str = String(str);
    const out = [];
    for (let i = 0; i < str.length; i++) {
      let c = str.charCodeAt(i);
      if (c >= 0xd800 && c < 0xdc00 && i + 1 < str.length) {
        const d = str.charCodeAt(i + 1);
        if (d >= 0xdc00 && d < 0xe000) { c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00); i++; } else c = 0xfffd;
      } else if (c >= 0xd800 && c < 0xe000) c = 0xfffd;
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return new Uint8Array(out);
  }
  function utf8Decode(bytes) {
    let s = '';
    const CHUNK = 8192;
    let parts = [];
    let i = 0;
    if (bytes.length >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) i = 3; // BOM
    const cps = [];
    while (i < bytes.length) {
      const b = bytes[i++];
      let cp;
      if (b < 0x80) cp = b;
      else if (b >= 0xc2 && b < 0xe0 && i < bytes.length && (bytes[i] & 0xc0) === 0x80) cp = ((b & 31) << 6) | (bytes[i++] & 63);
      else if (b >= 0xe0 && b < 0xf0 && i + 1 < bytes.length && (bytes[i] & 0xc0) === 0x80 && (bytes[i + 1] & 0xc0) === 0x80) { cp = ((b & 15) << 12) | ((bytes[i] & 63) << 6) | (bytes[i + 1] & 63); i += 2; }
      else if (b >= 0xf0 && b < 0xf5 && i + 2 < bytes.length && (bytes[i] & 0xc0) === 0x80) { cp = ((b & 7) << 18) | ((bytes[i] & 63) << 12) | ((bytes[i + 1] & 63) << 6) | (bytes[i + 2] & 63); i += 3; }
      else cp = 0xfffd;
      cps.push(cp);
      if (cps.length >= CHUNK) { parts.push(String.fromCodePoint(...cps)); cps.length = 0; }
    }
    if (cps.length) parts.push(String.fromCodePoint(...cps));
    s = parts.join('');
    return s;
  }
  const toBytes = (v) => {
    if (v == null) return new Uint8Array(0);
    if (v instanceof Uint8Array) return v;
    if (v instanceof ArrayBuffer) return new Uint8Array(v);
    if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    if (v instanceof Blob) return v._bytes;
    return utf8Encode(String(v));
  };
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(s = '') { return utf8Encode(s); }
    encodeInto(s, dest) { const b = utf8Encode(s); const n = Math.min(b.length, dest.length); dest.set(b.subarray(0, n)); return { read: s.length, written: n }; }
  }
  class TextDecoder {
    constructor(label = 'utf-8') {
      const l = String(label).toLowerCase();
      if (!['utf-8', 'utf8', 'unicode-1-1-utf-8'].includes(l)) throw new RangeError(`The encoding '${label}' is not supported by the Tangent engine yet`);
    }
    get encoding() { return 'utf-8'; }
    decode(v) { return utf8Decode(toBytes(v)); }
  }
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  function btoa(s) {
    s = String(s);
    let out = '';
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
      if (a > 255 || b > 255 || c > 255) throw new DOMException('The string to be encoded contains characters outside of the Latin1 range.', 'InvalidCharacterError');
      const n = (a << 16) | ((b || 0) << 8) | (c || 0);
      out += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '=');
    }
    return out;
  }
  function atob(s) {
    s = String(s).replace(/[\t\n\f\r ]/g, '');
    if (s.length % 4 === 0) s = s.replace(/==?$/, '');
    if (s.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(s)) throw new DOMException('The string to be decoded is not correctly encoded.', 'InvalidCharacterError');
    let out = '', buf = 0, bits = 0;
    for (const ch of s) { buf = (buf << 6) | B64.indexOf(ch); bits += 6; if (bits >= 8) { bits -= 8; out += String.fromCharCode((buf >> bits) & 255); } }
    return out;
  }

  // ---- Blob / File / FormData / object URLs ----------------------------------------------------
  class Blob {
    constructor(parts = [], opts = {}) {
      const chunks = Array.from(parts, toBytes);
      const total = chunks.reduce((n, c) => n + c.length, 0);
      this._bytes = new Uint8Array(total);
      let o = 0; for (const c of chunks) { this._bytes.set(c, o); o += c.length; }
      this.type = String(opts.type ?? '').toLowerCase();
    }
    get size() { return this._bytes.length; }
    text() { return Promise.resolve(utf8Decode(this._bytes)); }
    arrayBuffer() { return Promise.resolve(this._bytes.slice().buffer); }
    bytes() { return Promise.resolve(this._bytes.slice()); }
    slice(a = 0, b = this.size, type = '') { return new Blob([this._bytes.slice(a, b)], { type }); }
  }
  class File extends Blob {
    constructor(parts, name, opts = {}) { super(parts, opts); this.name = String(name); this.lastModified = opts.lastModified ?? Date.now(); }
  }
  class FormData {
    constructor() { this._e = []; }
    append(k, v) { this._e.push([String(k), v instanceof Blob ? v : String(v)]); }
    set(k, v) { this.delete(k); this.append(k, v); }
    get(k) { const e = this._e.find(([a]) => a === String(k)); return e ? e[1] : null; }
    getAll(k) { return this._e.filter(([a]) => a === String(k)).map(([, v]) => v); }
    has(k) { return this._e.some(([a]) => a === String(k)); }
    delete(k) { this._e = this._e.filter(([a]) => a !== String(k)); }
    entries() { return this._e[Symbol.iterator](); } keys() { return this._e.map(([k]) => k)[Symbol.iterator](); }
    values() { return this._e.map(([, v]) => v)[Symbol.iterator](); } forEach(cb, t) { for (const [k, v] of this._e) cb.call(t, v, k, this); }
    [Symbol.iterator]() { return this.entries(); }
  }
  const blobUrls = new Map();
  URL.createObjectURL = (blob) => { const u = `blob:${location.origin}/${crypto.randomUUID()}`; blobUrls.set(u, blob); return u; };
  URL.revokeObjectURL = (u) => { blobUrls.delete(String(u)); };

  // ---- fetch / XMLHttpRequest (performed by the host's network broker) -----------------------
  const netPending = new Map();
  // Request bodies: [bytes, default content-type] per the Fetch "extract a body" rules.
  function extractBody(body) {
    if (body == null) return [null, null];
    if (typeof body === 'string') return [utf8Encode(body), 'text/plain;charset=UTF-8'];
    if (body instanceof URLSearchParams) return [utf8Encode(body.toString()), 'application/x-www-form-urlencoded;charset=UTF-8'];
    if (body instanceof Blob) return [body._bytes, body.type || null];
    if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return [toBytes(body), null];
    if (body instanceof FormData) {
      const boundary = '----TangentFormBoundary' + crypto.randomUUID().replace(/-/g, '');
      const parts = [];
      for (const [k, v] of body._e) {
        const name = k.replace(/"/g, '%22');
        if (v instanceof Blob) {
          parts.push(utf8Encode(`--${boundary}\r\nContent-Disposition: form-data; name="${name}"; filename="${(v.name || 'blob').replace(/"/g, '%22')}"\r\nContent-Type: ${v.type || 'application/octet-stream'}\r\n\r\n`), v._bytes, utf8Encode('\r\n'));
        } else {
          parts.push(utf8Encode(`--${boundary}\r\nContent-Disposition: form-data; name="${name}"\r\n\r\n${v}\r\n`));
        }
      }
      parts.push(utf8Encode(`--${boundary}--\r\n`));
      return [new Blob(parts)._bytes, 'multipart/form-data; boundary=' + boundary];
    }
    return [utf8Encode(String(body)), 'text/plain;charset=UTF-8'];
  }
  function netRequest(method, url, cb, headers = null, body = null, credentials = 'same-origin') {
    const flat = [];
    if (headers) headers.forEach((v, k) => flat.push(k, v));
    const ab = body == null ? null : body.slice().buffer;
    const id = tg.netRequest(method, url, flat, ab, credentials);
    netPending.set(id, cb);
    return id;
  }
  const headersFromFlat = (flat) => { const h = new Headers(); for (let i = 0; i + 1 < flat.length; i += 2) h.append(flat[i], flat[i + 1]); return h; };
  const STATUS_TEXT = { 200: 'OK', 201: 'Created', 204: 'No Content', 301: 'Moved Permanently', 302: 'Found', 304: 'Not Modified',
    400: 'Bad Request', 401: 'Unauthorized', 403: 'Forbidden', 404: 'Not Found', 429: 'Too Many Requests', 500: 'Internal Server Error', 502: 'Bad Gateway', 503: 'Service Unavailable' };
  // The broker does not pass response headers through yet; derive Content-Type from the body and
  // URL so `res.headers.get('content-type')` checks (e.g. "includes json") behave.
  function sniffType(url, bytes) {
    const path = (() => { try { return new URL(url).pathname.toLowerCase(); } catch { return ''; } })();
    const ext = { '.json': 'application/json', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.html': 'text/html',
      '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.webp': 'image/webp', '.gif': 'image/gif', '.txt': 'text/plain', '.xml': 'application/xml' };
    for (const [e, t] of Object.entries(ext)) if (path.endsWith(e)) return t;
    let i = 0; while (i < bytes.length && i < 64 && (bytes[i] === 32 || bytes[i] === 9 || bytes[i] === 10 || bytes[i] === 13)) i++;
    if (bytes[i] === 0x7b || bytes[i] === 0x5b) return 'application/json';
    if (bytes[i] === 0x3c) return 'text/html';
    return 'text/plain';
  }
  class Headers {
    constructor(init) {
      this._m = new Map();
      if (init instanceof Headers) init.forEach((v, k) => this.append(k, v));
      else if (Array.isArray(init)) for (const [k, v] of init) this.append(k, v);
      else if (init && typeof init === 'object') for (const k of Object.keys(init)) this.append(k, init[k]);
    }
    append(k, v) { k = String(k).toLowerCase(); const o = this._m.get(k); this._m.set(k, o === undefined ? String(v) : o + ', ' + v); }
    set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); }
    get(k) { return this._m.get(String(k).toLowerCase()) ?? null; }
    has(k) { return this._m.has(String(k).toLowerCase()); }
    delete(k) { this._m.delete(String(k).toLowerCase()); }
    forEach(cb, t) { for (const [k, v] of [...this._m].sort()) cb.call(t, v, k, this); }
    entries() { return [...this._m].sort()[Symbol.iterator](); } keys() { return [...this._m.keys()].sort()[Symbol.iterator](); }
    values() { return [...this._m].sort().map(([, v]) => v)[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); }
    getSetCookie() { return []; }
  }
  class Body {
    _initBody(body) {
      this._bytes = body == null ? null : toBytes(body);
      this.bodyUsed = false;
    }
    _take() {
      if (this.bodyUsed) return Promise.reject(new TypeError('Body has already been consumed.'));
      this.bodyUsed = true;
      return Promise.resolve(this._bytes ?? new Uint8Array(0));
    }
    text() { return this._take().then(utf8Decode); }
    json() { return this.text().then((t) => JSON.parse(t)); }
    arrayBuffer() { return this._take().then((b) => b.slice().buffer); }
    bytes() { return this._take().then((b) => b.slice()); }
    blob() { return this._take().then((b) => new Blob([b], { type: this.headers.get('content-type') || '' })); }
    formData() { return Promise.reject(new TypeError('formData() is not supported by the Tangent engine yet')); }
    get body() { return null; } // no ReadableStream yet
  }
  class Response extends Body {
    constructor(body = null, init = {}) {
      super();
      this._initBody(body);
      this.status = init.status ?? 200;
      this.statusText = init.statusText ?? STATUS_TEXT[this.status] ?? '';
      this.headers = new Headers(init.headers);
      if (typeof body === 'string' && !this.headers.has('content-type')) this.headers.set('content-type', 'text/plain;charset=UTF-8');
      this.type = 'basic'; this.redirected = false; this._url = '';
    }
    get ok() { return this.status >= 200 && this.status < 300; }
    get url() { return this._url; }
    clone() { const r = new Response(this._bytes, { status: this.status, statusText: this.statusText, headers: this.headers }); r._url = this._url; return r; }
    static json(data, init = {}) { const r = new Response(JSON.stringify(data), init); r.headers.set('content-type', 'application/json'); return r; }
    static error() { const r = new Response(null, { status: 0 }); r.type = 'error'; return r; }
    static redirect(url, status = 302) { return new Response(null, { status, headers: { location: String(url) } }); }
  }
  class Request extends Body {
    constructor(input, init = {}) {
      super();
      const from = input instanceof Request ? input : null;
      this.url = new URL(from ? from.url : String(input), pageUrl()).href;
      this.method = String(init.method ?? from?.method ?? 'GET').toUpperCase();
      this.headers = new Headers(init.headers ?? from?.headers);
      this.signal = init.signal ?? from?.signal ?? null;
      this.credentials = init.credentials ?? 'same-origin'; this.mode = init.mode ?? 'cors'; this.cache = init.cache ?? 'default';
      this.redirect = init.redirect ?? 'follow'; this.referrer = 'about:client';
      this._initBody(init.body ?? from?._bytes ?? null);
    }
    clone() { return new Request(this); }
  }
  const abortError = (signal) => signal.reason ?? new DOMException('The operation was aborted.', 'AbortError');
  function fetch(input, init = {}) {
    return new Promise((resolve, reject) => {
      let req;
      try { req = new Request(input, init); } catch (e) { reject(new TypeError('Failed to fetch: ' + e.message)); return; }
      const signal = req.signal;
      if (signal && signal.aborted) { reject(abortError(signal)); return; }
      const url = req.url;
      if (url.startsWith('data:')) {
        const m = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(url);
        if (!m) { reject(new TypeError('Failed to fetch: bad data URL')); return; }
        const raw = m[2] ? atob(decodeURIComponent(m[3])) : decodeURIComponent(m[3]);
        const bytes = m[2] ? Uint8Array.from(raw, (c) => c.charCodeAt(0)) : utf8Encode(raw);
        resolve(new Response(bytes, { headers: { 'content-type': m[1] || 'text/plain;charset=US-ASCII' } }));
        return;
      }
      if (url.startsWith('blob:')) {
        const b = blobUrls.get(url);
        if (b) resolve(new Response(b._bytes, { headers: { 'content-type': b.type } })); else reject(new TypeError('Failed to fetch'));
        return;
      }
      const [body, defaultType] = extractBody(init.body ?? (input instanceof Request ? input._bytes : null));
      if (defaultType && !req.headers.has('content-type')) req.headers.set('content-type', defaultType);
      if (body && (req.method === 'GET' || req.method === 'HEAD')) { reject(new TypeError("Failed to execute 'fetch': Request with GET/HEAD method cannot have body.")); return; }
      const id = netRequest(req.method, url, (ok, status, buf, err, rh, finalUrl) => {
        if (!ok) { reject(new TypeError('Failed to fetch' + (err ? ': ' + err : ''))); return; }
        const bytes = req.method === 'HEAD' || buf === null ? new Uint8Array(0) : new Uint8Array(buf);
        const headers = headersFromFlat(rh || []);
        if (!headers.has('content-type') && bytes.length) headers.set('content-type', sniffType(url, bytes));
        const res = new Response(bytes, { status, headers });
        res._url = finalUrl || url;
        res.redirected = !!finalUrl && finalUrl !== url;
        resolve(res);
      }, req.headers, body, req.credentials);
      if (signal) signal.addEventListener('abort', () => { if (netPending.delete(id)) reject(abortError(signal)); });
    });
  }
  class XMLHttpRequestEventTarget extends EventTarget {}
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    constructor() {
      super();
      Object.assign(this, { readyState: 0, status: 0, statusText: '', responseType: '', response: null, responseURL: '',
        timeout: 0, withCredentials: false, _headers: new Headers(), _ctype: null, _id: null, _text: '' });
      this.upload = new XMLHttpRequestEventTarget();
    }
    get responseText() {
      if (this.responseType !== '' && this.responseType !== 'text') throw new DOMException("The value is only accessible if the object's 'responseType' is '' or 'text'", 'InvalidStateError');
      return this._text;
    }
    get responseXML() { return null; }
    open(method, url, async = true) {
      this._method = String(method).toUpperCase();
      this._url = new URL(String(url), pageUrl()).href;
      this._async = async !== false;
      this._set(1);
    }
    setRequestHeader(k, v) { this._headers.append(k, v); }
    getResponseHeader(k) { return this._rh ? this._rh.get(k) : null; }
    getAllResponseHeaders() { if (!this._rh) return ''; let s = ''; this._rh.forEach((v, k) => { s += `${k}: ${v}\r\n`; }); return s; }
    overrideMimeType(t) { this._override = String(t); }
    send(sendBody = null) {
      if (this.readyState !== 1) throw new DOMException("Failed to execute 'send': the object's state must be OPENED.", 'InvalidStateError');
      if (!this._async) throw new DOMException('Synchronous XMLHttpRequest is not supported by the Tangent engine', 'InvalidAccessError');
      this._fire('loadstart');
      const [body, defaultType] = this._method === 'GET' || this._method === 'HEAD' ? [null, null] : extractBody(sendBody);
      if (defaultType && !this._headers.has('content-type')) this._headers.set('content-type', defaultType);
      this._id = netRequest(this._method, this._url, (ok, status, buf, err, rh, finalUrl) => {
        this._id = null;
        if (!ok) { this.status = 0; this._set(4); this._fire('error'); this._fire('loadend'); return; }
        const bytes = buf === null ? new Uint8Array(0) : new Uint8Array(buf);
        this._rh = headersFromFlat(rh || []);
        if (!this._rh.has('content-type') && bytes.length) this._rh.set('content-type', sniffType(this._url, bytes));
        this.status = status; this.statusText = STATUS_TEXT[status] ?? ''; this.responseURL = finalUrl || this._url;
        this._ctype = this._override || this._rh.get('content-type');
        this._set(2); this._set(3);
        const text = utf8Decode(bytes);
        switch (this.responseType) {
          case 'json': try { this.response = JSON.parse(text); } catch { this.response = null; } break;
          case 'arraybuffer': this.response = bytes.slice().buffer; break;
          case 'blob': this.response = new Blob([bytes], { type: this._ctype }); break;
          case 'document': this.response = null; break;
          default: this._text = text; this.response = text;
        }
        this._set(4);
        this._fire('load'); this._fire('loadend');
      }, this._headers, body, this.withCredentials ? 'include' : 'same-origin');
      if (this.timeout > 0) addTimer(() => { if (this._id !== null) { netPending.delete(this._id); this._id = null; this._set(4); this._fire('timeout'); this._fire('loadend'); } }, this.timeout, [], false);
    }
    abort() {
      if (this._id === null) return;
      netPending.delete(this._id); this._id = null;
      this._set(4); this._fire('abort'); this._fire('loadend');
      this.readyState = 0;
    }
    _set(state) { this.readyState = state; this._fire('readystatechange'); }
    _fire(type) { invoke(this, new Event(type)); }
  }
  for (const [k, v] of Object.entries({ UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 })) { XMLHttpRequest[k] = v; XMLHttpRequest.prototype[k] = v; }
  class AbortSignal extends EventTarget {
    constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static abort(reason) { const c = new AbortController(); c.abort(reason); return c.signal; }
    static timeout(ms) { const c = new AbortController(); addTimer(() => c.abort(new DOMException('signal timed out', 'TimeoutError')), ms, [], false); return c.signal; }
    static any(signals) { const c = new AbortController(); for (const s of signals) { if (s.aborted) { c.abort(s.reason); break; } s.addEventListener('abort', () => c.abort(s.reason)); } return c.signal; }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(reason) {
      const s = this.signal;
      if (s.aborted) return;
      s.aborted = true;
      s.reason = reason ?? new DOMException('signal is aborted without reason', 'AbortError');
      invoke(s, new Event('abort'));
    }
  }

  // ---- storage, history, messaging, scheduling ------------------------------------------------
  // Web storage is per page and in memory only (no persistence yet — SECURITY.md: no storage).
  function makeStorage(persist = null, seed = null) {
    let m = null;
    const map = () => { if (!m) { m = new Map(Object.entries(seed ? seed() : {}).map(([k, v]) => [k, String(v)])); } return m; };
    const QUOTA = 5 * 1024 * 1024;
    const size = () => { let n = 0; for (const [k, v] of map()) n += k.length + v.length; return n; };
    const api = {
      get length() { return map().size; }, key: (i) => [...map().keys()][i] ?? null,
      getItem: (k) => (map().has(String(k)) ? map().get(String(k)) : null),
      setItem: (k, v) => {
        k = String(k); v = String(v);
        const old = map().get(k);
        if (size() - (old ? k.length + old.length : 0) + k.length + v.length > QUOTA) throw new DOMException('The quota has been exceeded.', 'QuotaExceededError');
        map().set(k, v); if (persist) persist('set', k, v);
      },
      removeItem: (k) => { if (map().delete(String(k)) && persist) persist('remove', String(k)); },
      clear: () => { map().clear(); if (persist) persist('clear'); },
    };
    const m_ = () => map();
    return new Proxy(api, {
      get: (t, k) => (k in t ? t[k] : typeof k === 'string' && m_().has(k) ? m_().get(k) : undefined),
      set: (t, k, v) => { if (k in t) return false; api.setItem(k, v); return true; },
      deleteProperty: (_, k) => { api.removeItem(k); return true; },
      has: (t, k) => k in t || m_().has(String(k)),
      ownKeys: () => [...m_().keys()],
      getOwnPropertyDescriptor: (_, k) => (m_().has(String(k)) ? { value: m_().get(String(k)), enumerable: true, configurable: true, writable: true } : undefined),
    });
  }
  // localStorage persists in the browser process (per origin): seeded from its snapshot, writes
  // reported back. sessionStorage lives for this page only.
  const localStorage = makeStorage((op, k, v) => tg.hostEvent('storage', JSON.stringify({ op, k, v })), () => {
    try { return JSON.parse(tg.initialStorage() || '{}'); } catch { return {}; }
  });
  const sessionStorage = makeStorage();
  const historyEntries = [{ state: null, url: null }];
  let historyIndex = 0;
  function setPageUrl(url) {
    const u = new URL(String(url), pageUrl());
    if (u.origin !== new URL(pageUrl()).origin) throw new DOMException(`A history state object with URL '${u.href}' cannot be created in a document with origin '${location.origin}'.`, 'SecurityError');
    urlOverride = u.href;
    tg.hostEvent('url', u.href); // the address bar follows the app's route
  }
  const history = ({
    get length() { return historyEntries.length; },
    get state() { return historyEntries[historyIndex].state; },
    scrollRestoration: 'auto',
    pushState(state, _t, url) { if (url != null) setPageUrl(url); historyEntries.splice(historyIndex + 1); historyEntries.push({ state, url: pageUrl() }); historyIndex++; },
    replaceState(state, _t, url) { if (url != null) setPageUrl(url); historyEntries[historyIndex] = { state, url: pageUrl() }; },
    go(n = 0) {
      const i = historyIndex + Number(n);
      if (!n || i < 0 || i >= historyEntries.length) return;
      queueTask(() => {
        historyIndex = i;
        if (historyEntries[i].url) { urlOverride = historyEntries[i].url; tg.hostEvent('url', urlOverride); }
        dispatch(global, Object.assign(new Event('popstate'), { state: historyEntries[i].state }));
      });
    },
    back() { this.go(-1); }, forward() { this.go(1); },
  });
  const queueTask = (fn) => addTimer(fn, 0, [], false);
  function queueMicrotask(fn) {
    if (typeof fn !== 'function') throw new TypeError("Failed to execute 'queueMicrotask': parameter 1 is not of type 'Function'.");
    Promise.resolve().then(() => { try { fn(); } catch (e) { reportError(e); } });
  }
  class MessageEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.data = init.data ?? null; this.origin = init.origin ?? ''; this.source = init.source ?? null; this.ports = init.ports ?? []; }
  }
  class MessagePort extends EventTarget {
    constructor() { super(); this._other = null; this._closed = false; }
    postMessage(data) { const o = this._other; if (o && !o._closed) queueTask(() => invoke(o, new MessageEvent('message', { data: structuredClone(data) }))); }
    start() {} close() { this._closed = true; }
  }
  class MessageChannel {
    constructor() { this.port1 = new MessagePort(); this.port2 = new MessagePort(); this.port1._other = this.port2; this.port2._other = this.port1; }
  }
  class BroadcastChannel extends EventTarget { constructor(name) { super(); this.name = String(name); } postMessage() {} close() {} }
  function postMessage(data, _origin) {
    const ev = new MessageEvent('message', { data: structuredClone(data), origin: location.origin, source: global });
    queueTask(() => dispatch(global, ev));
  }
  function structuredClone(v, seen = new Map()) {
    if (v === null || typeof v !== 'object') { if (typeof v === 'function' || typeof v === 'symbol') throw new DOMException('could not be cloned', 'DataCloneError'); return v; }
    if (seen.has(v)) return seen.get(v);
    let out;
    if (v instanceof Date) out = new Date(v.getTime());
    else if (v instanceof RegExp) out = new RegExp(v.source, v.flags);
    else if (v instanceof Map) { out = new Map(); seen.set(v, out); for (const [k, x] of v) out.set(structuredClone(k, seen), structuredClone(x, seen)); return out; }
    else if (v instanceof Set) { out = new Set(); seen.set(v, out); for (const x of v) out.add(structuredClone(x, seen)); return out; }
    else if (v instanceof ArrayBuffer) out = v.slice(0);
    else if (ArrayBuffer.isView(v)) out = new v.constructor(v);
    else if (v instanceof Blob) out = v;
    else if (v instanceof Error) { out = new v.constructor(v.message); out.stack = v.stack; }
    else if (Array.isArray(v)) { out = []; seen.set(v, out); for (const x of v) out.push(structuredClone(x, seen)); return out; }
    else if (v instanceof Node) throw new DOMException('could not be cloned', 'DataCloneError');
    else { out = {}; seen.set(v, out); for (const k of Object.keys(v)) out[k] = structuredClone(v[k], seen); return out; }
    seen.set(v, out);
    return out;
  }
  let idleId = 0;
  const idleTimers = new Map();
  function requestIdleCallback(fn, opts = {}) {
    const id = ++idleId;
    idleTimers.set(id, addTimer(() => { idleTimers.delete(id); fn({ didTimeout: false, timeRemaining: () => 25 }); }, Math.min(opts.timeout ?? 1, 50), [], false));
    return id;
  }
  function cancelIdleCallback(id) { const t = idleTimers.get(id); if (t !== undefined) timers.delete(t); idleTimers.delete(id); }

  // ---- observers backed by layout ------------------------------------------------------------
  // IntersectionObserver / ResizeObserver compute from real layout; they report on observe() and
  // again whenever the viewport scrolls (the host calls the `viewportChanged` hook).
  const intersectionObservers = new Set();
  class IntersectionObserverEntry { constructor(o) { Object.assign(this, o); } }
  class IntersectionObserver {
    constructor(cb, opts = {}) {
      this._cb = cb; this._els = new Map();
      this.root = opts.root ?? null; this.rootMargin = opts.rootMargin ?? '0px';
      this.thresholds = [].concat(opts.threshold ?? 0);
      this._margin = parseFloat(this.rootMargin) || 0;
    }
    observe(el) { if (!this._els.has(el)) { this._els.set(el, null); intersectionObservers.add(this); queueTask(() => this._check(true)); } }
    unobserve(el) { this._els.delete(el); }
    disconnect() { this._els.clear(); intersectionObservers.delete(this); }
    takeRecords() { return []; }
    _check(initial = false) {
      const vw = innerWidth, vh = innerHeight, m = this._margin;
      const entries = [];
      for (const [el, was] of this._els) {
        if (!el.isConnected) continue;
        const r = el.getBoundingClientRect();
        const ix = Math.max(0, Math.min(r.right, vw + m) - Math.max(r.left, -m));
        const iy = Math.max(0, Math.min(r.bottom, vh + m) - Math.max(r.top, -m));
        const area = r.width * r.height;
        const ratio = area > 0 ? Math.min(1, (ix * iy) / area) : (ix > 0 || iy > 0 || (r.top < vh + m && r.bottom > -m) ? 1 : 0);
        const isIntersecting = ratio > 0 || (area === 0 && r.top <= vh + m && r.bottom >= -m);
        if (initial || was === null || was !== isIntersecting) {
          this._els.set(el, isIntersecting);
          entries.push(new IntersectionObserverEntry({ target: el, isIntersecting, intersectionRatio: ratio, boundingClientRect: r,
            intersectionRect: new DOMRect(Math.max(r.left, 0), Math.max(r.top, 0), ix, iy), rootBounds: new DOMRect(0, 0, vw, vh), time: tg.now() }));
        }
      }
      if (entries.length) try { this._cb.call(this, entries, this); } catch (e) { reportError(e); }
    }
  }
  const resizeObservers = new Set();
  class ResizeObserver {
    constructor(cb) { this._cb = cb; this._els = new Map(); }
    observe(el) { this._els.set(el, null); resizeObservers.add(this); queueTask(() => this._check()); }
    unobserve(el) { this._els.delete(el); }
    disconnect() { this._els.clear(); resizeObservers.delete(this); }
    _check() {
      const entries = [];
      for (const [el, was] of this._els) {
        const r = el.getBoundingClientRect();
        const key = r.width + 'x' + r.height;
        if (key === was) continue;
        this._els.set(el, key);
        const size = [{ inlineSize: r.width, blockSize: r.height }];
        entries.push({ target: el, contentRect: new DOMRect(0, 0, r.width, r.height), borderBoxSize: size, contentBoxSize: size, devicePixelContentBoxSize: size });
      }
      if (entries.length) try { this._cb.call(this, entries, this); } catch (e) { reportError(e); }
    }
  }
  class PerformanceObserver { constructor(cb) { this._cb = cb; } observe() {} disconnect() {} takeRecords() { return []; } }
  // User Timing + entry lookups (marks/measures are real; no resource/paint timing entries yet).
  const perfEntries = [];
  const timeOrigin = Date.now() - tg.now();
  class PerformanceEntry { constructor(o) { Object.assign(this, o); } toJSON() { return { ...this }; } }
  const performance = {
    now: () => tg.now(), timeOrigin,
    mark(name, opts = {}) { const e = new PerformanceEntry({ name: String(name), entryType: 'mark', startTime: opts.startTime ?? tg.now(), duration: 0, detail: opts.detail ?? null }); perfEntries.push(e); return e; },
    measure(name, start, end) {
      const t = (m) => (typeof m === 'number' ? m : m == null ? undefined : perfEntries.findLast((e) => e.name === m)?.startTime);
      const o = typeof start === 'object' && start !== null ? start : { start, end };
      const s = t(o.start) ?? 0, en = t(o.end) ?? tg.now();
      const e = new PerformanceEntry({ name: String(name), entryType: 'measure', startTime: s, duration: en - s, detail: o.detail ?? null });
      perfEntries.push(e); return e;
    },
    getEntries: () => perfEntries.slice(),
    getEntriesByType: (t) => perfEntries.filter((e) => e.entryType === t),
    getEntriesByName: (n, t) => perfEntries.filter((e) => e.name === n && (!t || e.entryType === t)),
    clearMarks: (n) => { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === 'mark' && (n === undefined || perfEntries[i].name === n)) perfEntries.splice(i, 1); },
    clearMeasures: (n) => { for (let i = perfEntries.length - 1; i >= 0; i--) if (perfEntries[i].entryType === 'measure' && (n === undefined || perfEntries[i].name === n)) perfEntries.splice(i, 1); },
    clearResourceTimings() {}, setResourceTimingBufferSize() {},
    timing: { navigationStart: timeOrigin, fetchStart: timeOrigin, domLoading: timeOrigin, responseStart: timeOrigin, responseEnd: timeOrigin, loadEventEnd: 0, domContentLoadedEventEnd: 0 },
    navigation: { type: 0, redirectCount: 0 },
    toJSON() { return { timeOrigin }; },
    addEventListener() {}, removeEventListener() {},
  };
  // Path2D is a canvas path builder; there is no canvas rendering yet, so it only records nothing.
  class Path2D { constructor() {} addPath() {} closePath() {} moveTo() {} lineTo() {} bezierCurveTo() {} quadraticCurveTo() {} arc() {} arcTo() {} ellipse() {} rect() {} roundRect() {} }
  PerformanceObserver.supportedEntryTypes = Object.freeze([]);

  // ---- constructable stylesheets (Lit, many web components) --------------------------------
  // Adopted sheets are applied as document <style> elements: there are no shadow trees to scope
  // them to, so `:host` rules do not match (component styles are partly lost, content still renders).
  // <style>.sheet: a CSSOM view whose rules are mirrored into the element's text, so rules added
  // with insertRule (emotion, styled-components, JSS in production mode) are really applied.
  class CSSRule { constructor(text, sheet) { this.cssText = text; this.parentStyleSheet = sheet; const i = text.indexOf('{'); this.selectorText = i > 0 ? text.slice(0, i).trim() : ''; this.type = text.trim().startsWith('@media') ? 4 : 1; } }
  const elementSheets = new WeakMap();
  function splitRules(css) {
    const out = []; let depth = 0, start = 0, quote = null;
    for (let i = 0; i < css.length; i++) {
      const c = css[i];
      if (quote) { if (c === quote && css[i - 1] !== '\\') quote = null; continue; }
      if (c === '"' || c === "'") quote = c;
      else if (c === '{') depth++;
      else if (c === '}') { depth--; if (depth === 0) { out.push(css.slice(start, i + 1).trim()); start = i + 1; } }
      else if (c === ';' && depth === 0) { const r = css.slice(start, i + 1).trim(); if (r.startsWith('@')) out.push(r); start = i + 1; }
    }
    return out.filter(Boolean);
  }
  function sheetFor(el) {
    let sheet = elementSheets.get(el);
    if (!sheet) {
      sheet = {
        ownerNode: el, disabled: false, type: 'text/css', href: null, media: { mediaText: el.getAttribute('media') || '' },
        _rules: null,
        get cssRules() { if (this._rules === null) this._rules = splitRules(el.textContent).map((t) => new CSSRule(t, this)); return this._rules; },
        get rules() { return this.cssRules; },
        insertRule(rule, index = 0) {
          const rules = this.cssRules;
          if (index < 0 || index > rules.length) throw new DOMException('The index provided is outside the bounds of the rule list.', 'IndexSizeError');
          rules.splice(index, 0, new CSSRule(String(rule), this));
          this._sync();
          return index;
        },
        deleteRule(index) { this.cssRules.splice(index, 1); this._sync(); },
        addRule(sel, body, index) { return this.insertRule(`${sel} { ${body} }`, index ?? this.cssRules.length); },
        removeRule(i) { this.deleteRule(i ?? 0); },
        replaceSync(text) { el.textContent = String(text); this._rules = null; },
        _sync() { const rules = this._rules; tg.setText(el[ID], rules.map((r) => r.cssText).join('\n')); this._rules = rules; },
      };
      elementSheets.set(el, sheet);
    }
    return sheet;
  }
  Object.defineProperty(Document.prototype, 'styleSheets', { get() { const l = this.querySelectorAll('style').map(sheetFor); l.item = (i) => l[i] ?? null; return l; }, configurable: true });

  class CSSStyleSheet {
    constructor() { this._text = ''; this._el = null; this.disabled = false; }
    replaceSync(text) { this._text = String(text); if (this._el) this._el.textContent = this._text; }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
    get cssRules() { return []; }
    insertRule(rule) { this.replaceSync(this._text + '\n' + rule); return 0; }
    deleteRule() {}
    _adopt() {
      if (this._el) return;
      this._el = document.createElement('style');
      this._el.textContent = this._text.replace(/:host(\(([^)]*)\))?/g, (_m, _p, sel) => sel || '*'); // best effort
      (document.head || document.documentElement).appendChild(this._el);
    }
  }
  let adopted = [];
  const adoptedSheets = {
    get adoptedStyleSheets() { return adopted; },
    set adoptedStyleSheets(list) { adopted = Array.from(list); for (const s of adopted) if (s instanceof CSSStyleSheet) s._adopt(); },
  };
  Object.defineProperty(Document.prototype, 'adoptedStyleSheets', { ...Object.getOwnPropertyDescriptor(adoptedSheets, 'adoptedStyleSheets'), configurable: true });
  Object.defineProperty(Element.prototype, 'adoptedStyleSheets', { ...Object.getOwnPropertyDescriptor(adoptedSheets, 'adoptedStyleSheets'), configurable: true });

  // ---- computed style, scrolling, crypto ------------------------------------------------------
  function getComputedStyle(el) {
    if (!(el instanceof Element)) throw new TypeError("Failed to execute 'getComputedStyle': parameter 1 is not of type 'Element'.");
    const id = el[ID];
    const get = (p) => tg.computedStyle(id, p);
    const api = { getPropertyValue: (p) => get(String(p)), getPropertyPriority: () => '', item: () => '', get length() { return 0; } };
    return new Proxy(api, { get: (t, k) => (k in t ? t[k] : typeof k === 'string' ? get(camelToKebab(k)) : undefined), set: () => true });
  }
  const crypto = ({
    getRandomValues(arr) {
      if (!ArrayBuffer.isView(arr) || arr instanceof Float32Array || arr instanceof Float64Array) throw new DOMException('The provided ArrayBufferView is not an integer array', 'TypeMismatchError');
      if (arr.byteLength > 65536) throw new DOMException('The ArrayBufferView byte length exceeds 65536', 'QuotaExceededError');
      new Uint8Array(arr.buffer, arr.byteOffset, arr.byteLength).set(new Uint8Array(tg.randomBytes(arr.byteLength)));
      return arr;
    },
    randomUUID() {
      const b = new Uint8Array(tg.randomBytes(16));
      b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
      const h = [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
      return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
    },
    subtle: undefined, // WebCrypto subtle is not implemented: absent rather than faked
  });

  const hostMessageHandlers = new Map(); // kind -> fn(data), e.g. WebSocket events

  // ---- WebSocket (the socket itself lives in the browser process) ----------------------------
  const sockets = new Map();
  let nextSocketId = 1;
  const b64FromBytes = (bytes) => { let s = ''; for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000)); return btoa(s); };
  class CloseEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.code = init.code ?? 0; this.reason = init.reason ?? ''; this.wasClean = !!init.wasClean; }
  }
  class WebSocket extends EventTarget {
    constructor(url, protocols = []) {
      super();
      const u = new URL(String(url), pageUrl());
      if (u.protocol === 'http:') u.protocol = 'ws:'; else if (u.protocol === 'https:') u.protocol = 'wss:';
      if (u.protocol !== 'ws:' && u.protocol !== 'wss:') throw new DOMException(`The URL's scheme must be either 'ws' or 'wss'.`, 'SyntaxError');
      if (u.hash) throw new DOMException('The URL contains a fragment identifier.', 'SyntaxError');
      Object.assign(this, { url: u.href, readyState: 0, protocol: '', extensions: '', bufferedAmount: 0, binaryType: 'blob', _id: nextSocketId++ });
      sockets.set(this._id, this);
      tg.hostEvent('ws-open', JSON.stringify({ id: this._id, url: u.href, protocols: [].concat(protocols).map(String) }));
    }
    send(data) {
      if (this.readyState === 0) throw new DOMException("Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.", 'InvalidStateError');
      if (this.readyState !== 1) return;
      if (typeof data === 'string') tg.hostEvent('ws-send', JSON.stringify({ id: this._id, text: data }));
      else tg.hostEvent('ws-send', JSON.stringify({ id: this._id, b64: b64FromBytes(toBytes(data)) }));
    }
    close(code = 1000, reason = '') {
      if (this.readyState >= 2) return;
      this.readyState = 2;
      tg.hostEvent('ws-close', JSON.stringify({ id: this._id, code, reason: String(reason) }));
    }
  }
  for (const [k, v] of Object.entries({ CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 })) { WebSocket[k] = v; WebSocket.prototype[k] = v; }
  hostMessageHandlers.set('ws', (json) => {
    const m = JSON.parse(json);
    const ws = sockets.get(m.id);
    if (!ws) return;
    switch (m.ev) {
      case 'open': ws.readyState = 1; ws.protocol = m.protocol || ''; invoke(ws, new Event('open')); break;
      case 'message': {
        let data = m.text;
        if (m.b64 !== undefined) { const raw = atob(m.b64); const b = Uint8Array.from(raw, (c) => c.charCodeAt(0)); data = ws.binaryType === 'arraybuffer' ? b.buffer : new Blob([b]); }
        if (ws.readyState === 1) invoke(ws, new MessageEvent('message', { data, origin: new URL(ws.url).origin }));
        break;
      }
      case 'error':
        ws.readyState = 3; sockets.delete(m.id);
        invoke(ws, new Event('error'));
        invoke(ws, new CloseEvent('close', { code: 1006, reason: '', wasClean: false }));
        break;
      case 'close':
        ws.readyState = 3; sockets.delete(m.id);
        invoke(ws, new CloseEvent('close', { code: m.code, reason: m.reason, wasClean: !!m.clean }));
        break;
    }
  });

  // ---- module hooks -------------------------------------------------------------------------
  const webHooks = {
    netDone(id, ok, status, body, err, headers, url) {
      const cb = netPending.get(id);
      netPending.delete(id);
      if (cb) cb(ok, status, body, err, headers, url);
      return false;
    },
    scriptDone(id, ok) {
      const el = wrap(id);
      if (el) dispatch(el, new Event(ok ? 'load' : 'error'));
      return false;
    },
    watchModule(evaluation, url) {
      if (evaluation && typeof evaluation.then === 'function') evaluation.then(null, (e) => tg.log('error', `Uncaught (in module ${url}) ` + (e && e.stack ? e.stack : String(e))));
      return false;
    },
    afterModule(evaluation, namespace) {
      return evaluation && typeof evaluation.then === 'function' ? evaluation.then(() => namespace) : namespace;
    },
    wrapNode(id) { return wrap(id); },
    frameLoaded(id) {
      const el = wrap(id);
      if (el) dispatch(el, new Event('load'));
      return false;
    },
    hostMessage(kind, data) {
      const h = hostMessageHandlers.get(kind);
      if (h) h(data);
      return false;
    },
    viewportChanged() {
      for (const o of intersectionObservers) o._check();
      for (const o of resizeObservers) o._check();
      dispatch(document, new Event('scroll', { bubbles: true }));
      return false;
    },
  };
  const webDefs = {
    HTMLElement, SVGElement, SVGGraphicsElement, SVGSVGElement, HTMLMediaElement, HTMLTemplateElement,
    ...Object.fromEntries(Object.values(elementClasses).filter((c) => c !== HTMLElement).map((c) => [c.name, c])),
    NodeFilter, DOMRect, DOMRectReadOnly: DOMRect, MutationObserver, MutationRecord, customElements,
    TextEncoder, TextDecoder, btoa, atob, Blob, File, FormData, CSSStyleSheet, DOMParser, WebSocket, CloseEvent,
    fetch, Headers, Request, Response, XMLHttpRequest, XMLHttpRequestEventTarget, AbortController, AbortSignal,
    localStorage, sessionStorage, history, queueMicrotask, structuredClone, postMessage, reportError,
    MessageChannel, MessagePort, MessageEvent, BroadcastChannel, requestIdleCallback, cancelIdleCallback,
    IntersectionObserver, IntersectionObserverEntry, ResizeObserver, PerformanceObserver, PerformanceEntry, performance, Path2D, getComputedStyle, crypto,
    PopStateEvent: Event, FocusEvent: UIEvent, InputEvent: UIEvent, PointerEvent: MouseEvent, TouchEvent: UIEvent, WheelEvent: MouseEvent,
    get scrollX() { return tg.viewportScroll()[0]; }, get scrollY() { return tg.viewportScroll()[1]; },
    get pageXOffset() { return tg.viewportScroll()[0]; }, get pageYOffset() { return tg.viewportScroll()[1]; },
    scrollTo() {}, scrollBy() {}, scroll() {}, focus() {}, blur() {},
    get top() { return global; }, get parent() { return global; }, get frames() { return global; }, get opener() { return null; },
    get frameElement() { return null; }, get origin() { return location.origin; }, get isSecureContext() { return location.protocol === 'https:'; },
    get name() { return ''; }, set name(_v) {}, get closed() { return false; }, get length() { return 0; },
  };
