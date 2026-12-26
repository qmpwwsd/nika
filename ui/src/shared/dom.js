// The one helper that builds elements from text of the host. Strings become text nodes or textContent, never markup.

const COMMON = 'id role type name value title for scope href tabindex disabled hidden checked selected placeholder';
const OTHER = 'autocomplete spellcheck maxlength min max step open lang viewBox d fill stroke width height';
const NAMES = new Set(`${COMMON} ${OTHER}`.split(' '));
const BOOLEAN = new Set(['disabled', 'hidden', 'checked', 'open', 'selected']);
const PREFIXED = /^(?:aria|data)-[a-z0-9-]+$/;
const HANDLER = /^on[a-z]+$/;
const TAG = /^[a-z][a-z0-9]*$/;
// Tags that load or run something: text or an address on one of them is more than text.
const HOST_TAGS = new Set('script style iframe frame object embed base meta link template noscript'.split(' '));
// A route of the page, or the address of a claude.ai session.
const HREF = /^(?:#\/.*|https:\/\/claude\.ai\/code\/session_[A-Za-z0-9]{1,64})$/;

function setAttribute(element, name, value) {
  const absent = value === null || value === undefined || value === false;
  if (HANDLER.test(name)) {
    if (absent) return;
    if (typeof value !== 'function') throw new TypeError(`attribute: ${name}`);
    element.addEventListener(name.slice(2), value);
    return;
  }
  if (name !== 'class' && name !== 'text' && !NAMES.has(name) && !PREFIXED.test(name)) {
    throw new TypeError(`attribute: ${name}`);
  }
  // An ARIA state is a word: "false" says something that a missing attribute does not.
  if (name.startsWith('aria-') && typeof value === 'boolean') {
    element.setAttribute(name, String(value));
    return;
  }
  if (absent) return;
  if (BOOLEAN.has(name) && value !== true) throw new TypeError(`attribute: ${name}`);
  if (name === 'href' && !(typeof value === 'string' && HREF.test(value))) throw new TypeError('href');
  if (name === 'class') element.className = value;
  else if (name === 'text') element.textContent = value;
  else element.setAttribute(name, value === true ? '' : String(value));
}

/** The children as nodes: nested arrays flattened, empty values skipped, everything else that is no node as text. */
function nodes(children) {
  return children
    .flat(Infinity)
    .filter((c) => c !== null && c !== undefined && c !== false)
    .map((c) => (c instanceof Node ? c : document.createTextNode(String(c))));
}

/**
 * An HTML element. `attrs` takes `class`, `text`, `on<event>` functions, `aria-*`, `data-*` and a fixed list of names;
 * any other name throws, and so does a tag that loads or runs something. false, null and undefined leave an attribute
 * out, but `aria-*` writes false as "false".
 */
export function h(tag, attrs, ...children) {
  if (typeof tag !== 'string' || !TAG.test(tag) || HOST_TAGS.has(tag)) throw new TypeError(`tag: ${tag}`);
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attrs ?? {})) setAttribute(element, name, value);
  element.append(...nodes(children));
  return element;
}

/** `el.replaceChildren` with the child rules of `h`. */
export function setChildren(el, ...children) {
  el.replaceChildren(...nodes(children));
}

// Controls (C0, DEL, C1), bidi controls, zero-width and other unseen characters (soft hyphen, fillers, invisible
// operators, tags) and line separators. The joiner U+200D is not one of them: joined emoji need it.
const UNSAFE =
  /[\p{Cc}\p{Bidi_Control}\u00AD\u115F\u1160\u180E\u200B\u200C\u2028\u2029\u2060-\u2064\u206A-\u206F\u3164\uFEFF\uFFA0\u{E0000}-\u{E007F}]/gu;

/** `value` as one safe line of at most `max` code points; a longer one ends in "…". */
export function safeText(value, max = 200) {
  const points = [...String(value).replace(UNSAFE, '')];
  return points.length > max ? `${points.slice(0, max - 1).join('')}…` : points.join('');
}
