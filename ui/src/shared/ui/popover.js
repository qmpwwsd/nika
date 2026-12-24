// A box that floats beside its button and is not modal: what closes it, which box takes Esc and where it goes. The
// menu is one of these too.
import { h, setChildren } from '../dom.js';
import { isOff } from './button.js';
import { layerHost, ownLayer, returnFocus, tabbable } from './dialog.js';
import { place } from './place.js';

const stacks = new WeakMap(); // doc → the open layers, the top one last
let layers = 0;

function stackOf(doc) {
  if (!stacks.has(doc)) stacks.set(doc, []);
  return stacks.get(doc);
}

/** Places `box` beside `anchor` by CSSOM, which the CSP allows. */
export function position({ win, box, anchor, gap, side }) {
  const space = { left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight };
  // Before it is measured, so that the height is that of the wrapped box.
  box.style.setProperty('max-width', `${space.right - 16}px`);
  const [button, size] = [anchor.getBoundingClientRect(), box.getBoundingClientRect()];
  const spot = place({ button, box: size, space, gap, side });
  if (!spot) return;
  box.style.setProperty('left', `${spot.x}px`);
  box.style.setProperty('top', `${spot.y}px`);
  box.style.setProperty('max-width', `${spot.maxWidth}px`);
  box.style.setProperty('max-height', `${spot.maxHeight}px`);
}

/**
 * The top layer is the last one opened, unless a dialog was opened above it: that one holds neither the layer nor its
 * button.
 */
function isTop(doc, entry) {
  const dialog = [...doc.body.querySelectorAll('dialog[open]')].at(-1);
  return stackOf(doc).at(-1) === entry && (!dialog || dialog.contains(entry.el()));
}

/**
 * The listeners of one open layer; returns what takes them off again. `entry` is its place in the stack, `close` its
 * close and `onKey(event)` the keys other than Esc.
 */
function listen({ doc, win, button, entry, close, onKey }) {
  const keydown = (event) => {
    if (event.isComposing || !isTop(doc, entry)) return;
    if (event.key !== 'Escape') return onKey(event);
    // The dialog below must not see it.
    event.preventDefault();
    event.stopPropagation();
    close();
  };
  const pointerdown = (event) => {
    // A press in this layer, in one above it or on their buttons is not outside.
    const above = stackOf(doc).slice(stackOf(doc).indexOf(entry));
    if (!above.some((one) => one.has(event.target))) close({ focus: false });
  };
  const resize = () => close();
  const watcher = new win.MutationObserver(() => {
    const box = entry.el();
    if (!box.isConnected || !button.isConnected) close({ focus: box.contains(doc.activeElement) });
  });
  doc.addEventListener('keydown', keydown, true);
  doc.addEventListener('pointerdown', pointerdown, true);
  win.addEventListener('resize', resize);
  watcher.observe(doc.documentElement, { childList: true, subtree: true });
  return () => {
    doc.removeEventListener('keydown', keydown, true);
    doc.removeEventListener('pointerdown', pointerdown, true);
    win.removeEventListener('resize', resize);
    watcher.disconnect();
  };
}

/**
 * What a menu and a popover share. `role` is that of the box, `cls` its class, `fill(el, close)` puts its content in,
 * `start(el)` gives the first focus and `onKey(event, el, close)` takes the keys other than Esc.
 */
export function createLayer({ doc, win, button, role, cls, label, fill, start, onKey }) {
  let el = null;
  let unlisten = null;
  const entry = { el: () => el, has: (node) => el.contains(node) || button.contains(node) };
  button.setAttribute('aria-haspopup', role);
  button.setAttribute('aria-expanded', 'false');

  function open() {
    if (el || isOff(button) || button.disabled || !button.isConnected) return;
    layers += 1;
    const id = `nika-layer-${layers}`;
    el = h('div', { class: `layer ${cls}`, id, role, 'aria-label': label, tabindex: -1 });
    fill(el, close);
    ownLayer(el, button);
    layerHost(doc, button).append(el);
    button.setAttribute('aria-expanded', 'true');
    button.setAttribute('aria-controls', id);
    stackOf(doc).push(entry);
    unlisten = listen({ doc, win, button, entry, close, onKey: (event) => onKey(event, el, close) });
    position({ win, box: el, anchor: button });
    start(el);
  }

  /** `focus: false` leaves the focus where it is. */
  function close({ focus = true } = {}) {
    if (!el) return;
    unlisten();
    const stack = stackOf(doc);
    stack.splice(stack.indexOf(entry), 1);
    el.remove();
    el = null;
    button.setAttribute('aria-expanded', 'false');
    button.removeAttribute('aria-controls');
    if (focus) returnFocus({ doc, opener: button });
  }

  const toggle = () => (el ? close() : open());
  button.addEventListener('click', toggle);

  return {
    open,
    close,
    isOpen: () => el !== null,
    destroy() {
      close({ focus: false });
      button.removeEventListener('click', toggle);
      button.removeAttribute('aria-haspopup');
      button.removeAttribute('aria-expanded');
    },
  };
}

/** Tab past an end of the popover leaves it, from its button. */
function leave({ doc, event, el, close }) {
  const { activeElement } = doc;
  if (event.key !== 'Tab' || !el.contains(activeElement)) return;
  const controls = tabbable(el);
  if (controls.length > 0 && activeElement !== (event.shiftKey ? controls[0] : controls.at(-1))) return;
  // Forward, the browser goes on from the button by itself; back, the button is where it should stop.
  if (event.shiftKey) event.preventDefault();
  close();
}

/**
 * A dialog that is not modal, beside `button`. `render({ close })` gives its content at each open. Gives
 * `{ open(), close({ focus }), isOpen(), destroy() }`.
 */
export function createPopover({ doc, win, button, render, label }) {
  return createLayer({
    doc,
    win,
    button,
    label,
    role: 'dialog',
    cls: 'popover',
    fill: (el, close) => setChildren(el, render({ close })),
    start: (el) => (tabbable(el)[0] ?? el).focus(),
    onKey: (event, el, close) => leave({ doc, event, el, close }),
  });
}
