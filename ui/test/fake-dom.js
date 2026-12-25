// A small fake DOM for the 1.0 page tests: what shared/dom.js and the page modules touch. It is not a browser;
// the browser itself is exercised by hand. Install it around a test file with installDom() in before() and the returned
// restore() in after().

export const focus = { el: null };
/** How many dialogs were shown, which orders the modal ones. */
let shown = 0;

const HTML_NS = 'http://www.w3.org/1999/xhtml';
/** Tags that take the tab order without a `tabindex`; `a` only with an href. */
const TABBABLE = new Set(['button', 'input', 'select', 'textarea']);
// The only selectors the fake reads: tag, .class, [attr], [attr="v"] and their compounds.
const COMPOUND = /^([a-zA-Z][\w-]*)?((?:\.[\w-]+|\[[\w-]+(?:="[^"]*")?\])*)$/;
const PART = /\.([\w-]+)|\[([\w-]+)(?:="([^"]*)")?\]/g;

/** The part of `element.style` the page code uses (setProperty / removeProperty); `props` shows what is set. */
export function fakeStyle() {
  return {
    props: {},
    setProperty(k, v) {
      this.props[k] = String(v);
    },
    removeProperty(k) {
      delete this.props[k];
    },
  };
}

/** `selector` as `{ tag, classes, attrs }`; anything outside the small grammar throws, so no test passes by accident. */
function parseSelector(selector) {
  const m = COMPOUND.exec(selector);
  if (!m || selector === '') throw new SyntaxError(`fake DOM selector: ${selector}`);
  const classes = [];
  const attrs = [];
  for (const [, cls, name, value] of m[2].matchAll(PART)) {
    if (cls) classes.push(cls);
    else attrs.push([name, value]);
  }
  return { tag: m[1]?.toLowerCase(), classes, attrs };
}

export class El {
  constructor(tag, text = '', namespaceURI = HTML_NS) {
    this.tag = tag;
    this.namespaceURI = namespaceURI;
    this.attrs = {};
    this.kids = [];
    this.listeners = {};
    this.parent = null;
    this.own = text;
    this.value = '';
    this.checked = false;
    this.style = fakeStyle();
    this.scrollTop = 0;
    this.rect = { x: 0, y: 0, width: 0, height: 0 };
  }

  // As in a browser, these properties and their attributes are one thing.
  get className() {
    return this.attrs.class ?? '';
  }

  set className(v) {
    this.attrs.class = String(v);
  }

  get hidden() {
    return 'hidden' in this.attrs;
  }

  set hidden(v) {
    this.reflect('hidden', v);
  }

  get disabled() {
    return 'disabled' in this.attrs;
  }

  set disabled(v) {
    this.reflect('disabled', v);
  }

  get open() {
    return 'open' in this.attrs;
  }

  set open(v) {
    this.reflect('open', v);
  }

  reflect(name, on) {
    if (on) this.attrs[name] = '';
    else delete this.attrs[name];
  }

  get dataset() {
    return new Proxy(this, {
      get: (t, k) => t.attrs[`data-${k}`],
      set: (t, k, v) => {
        t.attrs[`data-${k}`] = String(v);
        return true;
      },
      deleteProperty: (t, k) => delete t.attrs[`data-${k}`],
    });
  }

  setAttribute(k, v) {
    this.attrs[k] = String(v);
    if (k === 'checked') this.checked = true;
  }

  getAttribute(k) {
    return this.attrs[k] ?? null;
  }

  removeAttribute(k) {
    delete this.attrs[k];
  }

  hasAttribute(k) {
    return k in this.attrs;
  }

  append(...nodes) {
    for (const n of nodes) {
      const node = this.adopt(n);
      this.kids.push(node);
    }
  }

  replaceChildren(...nodes) {
    this.detachAll();
    this.append(...nodes);
    // 0.6.0 (LC): as in WebKit, a menu is back at its top after this (Chrome keeps the offset)
    if (this.className.split(' ').includes('menu')) this.scrollTop = 0;
  }

  detachAll() {
    for (const k of this.kids) k.parent = null;
    this.kids = [];
  }

  /** As in the DOM, a node that is appended leaves its old parent. */
  adopt(n) {
    const node = typeof n === 'string' ? new El('#text', n) : n;
    node.remove();
    node.parent = this;
    return node;
  }

  remove() {
    if (this.parent) this.parent.kids = this.parent.kids.filter((k) => k !== this);
    this.parent = null;
  }

  /** As in the DOM, `node` goes in before this one, and its siblings stay where they are. */
  before(node) {
    const added = this.parent.adopt(node);
    this.parent.kids.splice(this.parent.kids.indexOf(this), 0, added);
  }

  replaceWith(node) {
    this.before(node);
    this.remove();
  }

  get childNodes() {
    return this.kids;
  }

  get firstElementChild() {
    return this.children[0] ?? null;
  }

  get children() {
    return this.kids.filter((k) => k.tag !== '#text');
  }

  set textContent(v) {
    this.detachAll();
    this.own = String(v);
  }

  get textContent() {
    return this.own + this.kids.map((k) => k.textContent).join('');
  }

  contains(node) {
    for (let n = node; n; n = n.parent) if (n === this) return true;
    return false;
  }

  get isConnected() {
    let n = this;
    while (n.parent) n = n.parent;
    return n === globalThis.document?.documentElement;
  }

  matches(selector) {
    const { tag, classes, attrs } = parseSelector(selector);
    if (this.tag === '#text') return false;
    if (tag && this.tag.toLowerCase() !== tag) return false;
    const own = this.className.split(' ');
    if (!classes.every((c) => own.includes(c))) return false;
    return attrs.every(([name, value]) => {
      const has = this.attrs[name];
      return has !== undefined && (value === undefined || has === value);
    });
  }

  closest(selector) {
    for (let n = this; n; n = n.parent) if (n.matches(selector)) return n;
    return null;
  }

  querySelectorAll(selector) {
    parseSelector(selector);
    return this.all((n) => n.matches(selector));
  }

  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }

  get tabIndex() {
    if (this.attrs.tabindex !== undefined) return Number(this.attrs.tabindex);
    return TABBABLE.has(this.tag) || (this.tag === 'a' && this.attrs.href !== undefined) ? 0 : -1;
  }

  set tabIndex(v) {
    this.setAttribute('tabindex', v);
  }

  getBoundingClientRect() {
    const { x, y, width, height } = this.rect;
    return { x, y, width, height, top: y, left: x, right: x + width, bottom: y + height };
  }

  addEventListener(type, fn) {
    this.listeners[type] ??= [];
    this.listeners[type].push(fn);
  }

  /**
   * Calls the listeners for `event.type`: the document's capture listeners, then here and, when `event.bubbles`, on
   * every ancestor and the document, until one stops it.
   */
  dispatchEvent(event) {
    Object.defineProperty(event, 'target', { value: this, configurable: true });
    let stopped = false;
    event.preventDefault ??= () => {
      event.defaultPrevented = true;
    };
    event.stopPropagation ??= () => {
      stopped = true;
      event.stopped = true;
    };
    const doc = this.isConnected ? globalThis.document : null;
    const call = (list) => {
      for (const fn of [...list]) fn(event);
      return !(stopped || event.cancelBubble);
    };
    if (doc?.listening && !call(doc.listening(event.type, true))) return !event.defaultPrevented;
    for (let n = this; n; n = event.bubbles ? n.parent : null) {
      Object.defineProperty(event, 'currentTarget', { value: n, configurable: true });
      if (!call(n.listeners[event.type] ?? [])) return !event.defaultPrevented;
    }
    if (event.bubbles && doc?.listening) call(doc.listening(event.type, false));
    return !event.defaultPrevented;
  }

  fire(type, extra = {}) {
    const e = {
      type,
      target: this,
      defaultPrevented: false,
      preventDefault() {
        this.defaultPrevented = true;
      },
      stopPropagation() {
        this.stopped = true;
      },
      ...extra,
    };
    for (const fn of this.listeners[type] ?? []) fn(e);
    return e;
  }

  click() {
    if (!this.disabled) this.dispatchEvent({ type: 'click', bubbles: true, defaultPrevented: false });
  }

  /** As in a browser, what is outside the last opened modal dialog is inert. */
  get inert() {
    const root = globalThis.document?.documentElement;
    const modals = root?.querySelectorAll('dialog[open]').filter((el) => el.shown) ?? [];
    const top = modals.sort((a, b) => a.shown - b.shown).at(-1);
    return Boolean(top) && !top.contains(this);
  }

  focus(opts) {
    if (this.disabled || !this.isConnected || this.inert) return;
    const before = focus.el;
    focus.el = this;
    this.focusOpts = opts ?? null;
    if (before === this) return;
    if (before?.isConnected) before.dispatchEvent({ type: 'focusout', bubbles: true, relatedTarget: this });
    this.dispatchEvent({ type: 'focusin', bubbles: true, relatedTarget: before });
  }

  /** As in a browser, only a connected dialog opens, and only a closed one. */
  showModal() {
    if (!this.isConnected || this.open) throw new Error('InvalidStateError');
    this.open = true;
    this.modal = true;
    shown += 1;
    this.shown = shown;
  }

  /** Closes an open dialog; its close event comes later, as a task does. */
  close() {
    if (!this.open) return;
    this.open = false;
    setImmediate(() => this.fire('close'));
  }

  /** Esc on a modal dialog: a cancel event, and a close unless a listener prevents it. */
  pressEscape() {
    if (this.open && !this.fire('cancel').defaultPrevented) this.close();
  }

  removeEventListener(type, fn) {
    this.listeners[type] = (this.listeners[type] ?? []).filter((other) => other !== fn);
  }

  /** Text as a screen reader builds a name from it: hidden and aria-hidden parts are left out. */
  get accName() {
    const silent = this.hidden || this.attrs['aria-hidden'] === 'true';
    return silent ? '' : this.own + this.kids.map((k) => k.accName).join('');
  }

  all(pred, out = []) {
    for (const k of this.kids) {
      if (pred(k)) out.push(k);
      k.all(pred, out);
    }
    return out;
  }

  /** The first descendant (or this node) with `data-fk` equal to `fk`. */
  byFk(fk) {
    return this.all((n) => n.attrs['data-fk'] === fk)[0] ?? null;
  }
}

export const withClass = (cls) => (n) => n.className.split(' ').includes(cls);

/** Puts the fake `document` and `Node` on globalThis; returns the function that puts the old ones back. */
export function installDom(extra = {}) {
  const saved = { document: globalThis.document, Node: globalThis.Node };
  const documentElement = new El('html');
  const body = new El('body');
  documentElement.append(body);
  globalThis.Node = El;
  const heard = [];
  globalThis.document = {
    addEventListener(type, fn, capture = false) {
      heard.push({ type, fn, capture });
    },
    removeEventListener(type, fn, capture = false) {
      const at = heard.findIndex((one) => one.type === type && one.fn === fn && one.capture === capture);
      if (at >= 0) heard.splice(at, 1);
    },
    listening(type, capture) {
      return heard.filter((one) => one.type === type && one.capture === capture).map((one) => one.fn);
    },
    /** How many listeners of `type`, or of any, are on the document. */
    count: (type) => heard.filter((one) => !type || one.type === type).length,
    documentElement,
    body,
    createElement: (tag) => new El(tag),
    createTextNode: (t) => new El('#text', t),
    createElementNS: (ns, tag) => new El(tag, '', ns),
    ...extra,
  };
  Object.defineProperty(globalThis.document, 'activeElement', { get: () => focus.el, configurable: true });
  return () => {
    globalThis.document = saved.document;
    globalThis.Node = saved.Node;
  };
}
