// A modal dialog over the native <dialog>: where focus starts, what closes it and where focus goes back.
import { h } from '../dom.js';

const CONTROLS = ['button', 'input', 'select', 'textarea', 'a[href]', '[tabindex]'];
const DESTRUCTIVE = ['.btn-danger', '.btn-danger-fill'];
let dialogs = 0;

const matchesAny = (el, selectors) => selectors.some((selector) => el.matches(selector));

const inTabOrder = (el) => matchesAny(el, CONTROLS) && !el.disabled && el.getAttribute('tabindex') !== '-1';

/** The controls under `node` in the tab order, in document order; a hidden part has none. */
export function tabbable(node) {
  return [...node.children]
    .filter((child) => !child.hidden)
    .flatMap((child) => (inTabOrder(child) ? [child, ...tabbable(child)] : tabbable(child)));
}

// Who opened each dialog, menu and popover. The entry outlives the box, so an opener that went with its box still
// leads back to what opened the box.
const owners = new WeakMap();

/** Remembers that `opener` opened the box `el`. */
export function ownLayer(el, opener) {
  el.setAttribute('data-layer', '');
  owners.set(el, opener);
}

/** Where a box beside `el` goes: into the open dialog that holds `el`, since that one lies above the body. */
export const layerHost = (doc, el) => el.closest('dialog[open]') ?? doc.body;

function takesFocus(doc, el) {
  if (!el.isConnected || el.closest('[hidden]')) return false;
  el.focus();
  // A disabled or unseen element takes no focus.
  return doc.activeElement === el;
}

/** The dialog on top: the last one opened, since each is appended to the body. */
export const topDialog = (doc) => [...doc.body.querySelectorAll('dialog[open]')].at(-1) ?? null;

/**
 * Gives the focus back: to `opener`; if it is gone or hidden, to what opened the dialog, menu or popover it was in,
 * and so on; else to the title of the dialog on top; with no dialog, to the page's h1.
 */
export function returnFocus({ doc, opener }) {
  for (let el = opener; el; el = owners.get(el.closest('[data-layer]'))) {
    if (takesFocus(doc, el)) return;
  }
  // A modal dialog leaves the rest of the page unable to take the focus.
  const dialog = topDialog(doc);
  if (dialog) {
    // A dialog that already holds the focus keeps it where it is.
    if (!dialog.contains(doc.activeElement)) dialog.querySelector('.dialog-title')?.focus();
    return;
  }
  const heading = doc.documentElement.querySelector('h1');
  // A heading takes focus only with a tabindex.
  if (heading && !heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1');
  heading?.focus();
}

/** Calls `onPress` for a press that starts and ends on the backdrop, which is `el` outside its box. */
function backdrop(el, onPress) {
  let down = false;
  let up = false;
  return {
    pointerdown: (event) => {
      down = event.button === 0 && event.target === el;
      up = false;
    },
    pointerup: (event) => {
      up = event.target === el;
    },
    click: () => {
      if (down && up) onPress();
      down = false;
    },
  };
}

/** Opens a dialog on `doc` and gives `{ el, close }`. It closes once. */
export function openDialog({ doc, title, body = null, actions = [], opener = null }) {
  dialogs += 1;
  const id = `nika-dialog-${dialogs}`;
  const heading = h('h2', { class: 'dialog-title', id, tabindex: -1 }, title);
  const bodyId = body === null ? null : `${id}-body`;
  const box = h(
    'div',
    { class: 'dialog-box' },
    heading,
    h('div', { class: 'dialog-body', id: bodyId }, body),
    h('div', { class: 'dialog-actions' }, actions),
    // Where the page speaks while the dialog is open.
    h('div', { class: 'dialog-say', role: 'status', 'aria-live': 'polite', 'aria-atomic': 'false' }),
  );
  const el = h('dialog', { class: 'dialog', 'aria-labelledby': id, 'aria-describedby': bodyId }, box);
  let done = false;
  const listeners = {
    // Esc.
    cancel: (event) => {
      event.preventDefault();
      close();
    },
    // The browser may close it by itself, for one on a second Esc.
    close: () => close(),
    ...backdrop(el, () => close()),
  };

  function close() {
    if (done) return;
    done = true;
    for (const [type, listener] of Object.entries(listeners)) el.removeEventListener(type, listener);
    // Somebody else took it away: focus is theirs.
    if (!el.isConnected) return;
    // Another dialog that is open holds the focus: it keeps it.
    const other = doc.activeElement?.closest('dialog[open]');
    const taken = Boolean(other) && other !== el && other.isConnected;
    if (el.open) el.close();
    el.remove();
    if (!taken) returnFocus({ doc, opener });
  }

  for (const [type, listener] of Object.entries(listeners)) el.addEventListener(type, listener);
  if (opener) ownLayer(el, opener);
  doc.body.append(el);
  el.showModal();
  (tabbable(box).find((control) => !matchesAny(control, DESTRUCTIVE)) ?? heading).focus();
  return { el, close };
}
