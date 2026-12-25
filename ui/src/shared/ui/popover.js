// A box that floats beside its button and is not modal: what closes it, which box takes Esc and where it goes. The
// menu is one of these too.
import { h, setChildren } from '../dom.js';
import { isOff } from './button.js';
import { layerHost, ownLayer, returnFocus, tabbable, topDialog } from './dialog.js';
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
  // Before it is measured, so that the height is that of the wrapped box; the limits of an earlier place go too.
  box.style.setProperty('max-width', `${space.right - 16}px`);
  box.style.removeProperty('max-height');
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
  const dialog = topDialog(doc);
  return stackOf(doc).at(-1) === entry && (!dialog || dialog.contains(entry.el()));
}

/**
 * The listeners of one open layer; returns what takes them off again. `entry` is its place in the stack, `close` its
 * close and `onKey(event)` the keys other than Esc. With `leaves`, the layer closes when the focus leaves it.
 */
function listen({ doc, win, button, entry, close, onKey, leaves }) {
  // In this layer, in one above it or on their buttons.
  const within = (node) =>
    stackOf(doc)
      .slice(stackOf(doc).indexOf(entry))
      .some((one) => one.has(node));
  const keydown = (event) => {
    if (event.isComposing || !isTop(doc, entry)) return;
    if (event.key !== 'Escape') return onKey(event);
    // The dialog below must not see it.
    event.preventDefault();
    event.stopPropagation();
    close();
  };
  const pointerdown = (event) => {
    if (!within(event.target)) close({ focus: false });
  };
  // Null is another window or a removed element. A dialog that does not hold this layer lies above it. What holds the
  // button gets the focus of a press on it in WebKit: the click that follows closes the layer.
  const focusout = ({ relatedTarget: to }) => {
    if (!to || within(to) || to.contains(button)) return;
    const dialog = to.closest('dialog[open]');
    if (!dialog || dialog.contains(entry.el())) close({ focus: false });
  };
  const resize = () => close();
  const watcher = new win.MutationObserver(() => {
    const box = entry.el();
    if (!box.isConnected || !button.isConnected) close({ focus: box.contains(doc.activeElement) });
  });
  doc.addEventListener('keydown', keydown, true);
  doc.addEventListener('pointerdown', pointerdown, true);
  if (leaves) doc.addEventListener('focusout', focusout, true);
  win.addEventListener('resize', resize);
  watcher.observe(doc.documentElement, { childList: true, subtree: true });
  return () => {
    doc.removeEventListener('keydown', keydown, true);
    doc.removeEventListener('pointerdown', pointerdown, true);
    doc.removeEventListener('focusout', focusout, true);
    win.removeEventListener('resize', resize);
    watcher.disconnect();
  };
}

/**
 * What a menu and a popover share. `role` is that of the box, `cls` its class, `fill(el, close)` puts its content in,
 * `start(el)` gives the first focus, `onKey(event, el, close)` takes the keys other than Esc and `leaves` closes it
 * when the focus leaves it. `onClose()` hears of every close of an open box.
 */
export function createLayer({ doc, win, button, role, cls, label, fill, start, onKey, leaves, onClose }) {
  let el = null;
  let unlisten = null;
  // Cleared by `close`, also by one that `fill` calls.
  let wanted = false;
  const entry = { el: () => el, has: (node) => el.contains(node) || button.contains(node) };
  button.setAttribute('aria-haspopup', role);
  button.setAttribute('aria-expanded', 'false');

  function open() {
    if (el || isOff(button) || button.disabled || !button.isConnected) return;
    layers += 1;
    const id = `nika-layer-${layers}`;
    const box = h('div', { class: `layer ${cls}`, id, role, 'aria-label': label, tabindex: -1 });
    // The content first: a `fill` that throws or closes leaves nothing behind.
    wanted = true;
    fill(box, close);
    if (!wanted) return;
    el = box;
    ownLayer(el, button);
    layerHost(doc, button).append(el);
    button.setAttribute('aria-expanded', 'true');
    button.setAttribute('aria-controls', id);
    stackOf(doc).push(entry);
    unlisten = listen({ doc, win, button, entry, close, leaves, onKey: (event) => onKey(event, el, close) });
    position({ win, box: el, anchor: button });
    start(el);
  }

  /** `focus: false` leaves the focus where it is. */
  function close({ focus = true } = {}) {
    wanted = false;
    if (!el) return;
    unlisten();
    const stack = stackOf(doc);
    stack.splice(stack.indexOf(entry), 1);
    el.remove();
    el = null;
    button.setAttribute('aria-expanded', 'false');
    button.removeAttribute('aria-controls');
    onClose?.();
    if (focus) returnFocus({ doc, opener: button });
  }

  /** Places the open box again, for content whose size changed. */
  function replace() {
    if (el) position({ win, box: el, anchor: button });
  }

  const toggle = () => (el ? close() : open());
  button.addEventListener('click', toggle);

  return {
    open,
    close,
    place: replace,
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
  // Back from the box itself is back from the first control.
  const ends = event.shiftKey ? [el, controls[0]] : [controls.at(-1)];
  if (controls.length > 0 && !ends.includes(activeElement)) return;
  // Forward, the browser goes on from the button by itself; back, the button is where it should stop.
  if (event.shiftKey) event.preventDefault();
  close();
}

/**
 * A dialog that is not modal, beside `button`. `render({ close })` gives its content at each open. Gives
 * `{ open(), close({ focus }), place(), isOpen(), destroy() }`.
 */
export function createPopover({ doc, win, button, render, label, onClose }) {
  return createLayer({
    doc,
    win,
    button,
    label,
    onClose,
    role: 'dialog',
    cls: 'popover',
    leaves: true,
    fill: (el, close) => setChildren(el, render({ close })),
    start: (el) => (tabbable(el)[0] ?? el).focus(),
    onKey: (event, el, close) => leave({ doc, event, el, close }),
  });
}
