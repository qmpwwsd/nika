// A modal dialog over the native <dialog>: where focus starts, what closes it and where focus goes back.
import { h } from '../dom.js';

const CONTROLS = ['button', 'input', 'select', 'textarea', 'a[href]', '[tabindex]'];
const DESTRUCTIVE = ['.btn-danger', '.btn-danger-fill'];
let dialogs = 0;

const matchesAny = (el, selectors) => selectors.some((selector) => el.matches(selector));

/** A control focus may start on: in the tab order and not destructive. */
function startsHere(el) {
  if (!matchesAny(el, CONTROLS) || matchesAny(el, DESTRUCTIVE)) return false;
  return !el.disabled && el.getAttribute('tabindex') !== '-1';
}

/** The first control under `node` to start on, in document order; a hidden part has none. */
function firstControl(node) {
  for (const child of node.children) {
    if (child.hidden) continue;
    const found = startsHere(child) ? child : firstControl(child);
    if (found) return found;
  }
  return null;
}

function focusBack(doc, opener) {
  if (opener?.isConnected) {
    opener.focus();
    // A disabled or hidden element takes no focus.
    if (doc.activeElement === opener) return;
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
    if (el.open) el.close();
    el.remove();
    focusBack(doc, opener);
  }

  for (const [type, listener] of Object.entries(listeners)) el.addEventListener(type, listener);
  doc.body.append(el);
  el.showModal();
  (firstControl(box) ?? heading).focus();
  return { el, close };
}
