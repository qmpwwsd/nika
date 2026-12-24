// Which shortcut a key press is, and the one listener that runs it.
import { SHORTCUTS } from './list.js';

const MODIFIERS = { Meta: 'metaKey', Control: 'ctrlKey', Alt: 'altKey' };
const SHOWN = { Meta: '⌘', Control: 'Ctrl', ArrowLeft: '←' };
const FIELDS = ['input', 'textarea', 'select'];

export const isMac = (navigator) => /^Mac/.test(navigator?.platform ?? '');

export const platformOf = (mac) => (mac ? 'mac' : 'other');

export const keyName = (key) => SHOWN[key] ?? key;

/** `{ text, aria }` of the first combo of the shortcut `id`. */
export function hint(id, { mac }) {
  const [combo] = SHORTCUTS.find((one) => one.id === id).keys[platformOf(mac)];
  return { text: combo.map(keyName).join(mac ? '' : ' '), aria: combo.join('+') };
}

/** Whether the press `event` is `combo`. */
function isCombo(event, combo) {
  const key = combo.at(-1);
  // "+" is on the key of "=".
  const pressed = event.key === '+' ? '=' : event.key;
  if (pressed.toLowerCase() !== key.toLowerCase()) return false;
  // Many keyboards need Shift for a character; with a letter or a named key it makes another key.
  if (event.shiftKey && (key.length !== 1 || /\p{L}/u.test(key))) return false;
  return Object.entries(MODIFIERS).every(([name, flag]) => Boolean(event[flag]) === combo.includes(name));
}

/**
 * The action of the press `event`, or null. `inText` says that it was typed into a text field, `dialogOpen` that a
 * dialog, menu or popover holds the keyboard, `single` that single-key shortcuts are on.
 */
export function matchKey(event, { mac, inText, dialogOpen, single }) {
  if (event.isComposing || event.defaultPrevented || event.getModifierState?.('AltGraph')) return null;
  // Some events that a browser makes itself, for one on autofill, name no key.
  if (typeof event.key !== 'string') return null;
  const fits = (combo) => (combo.length === 1 ? single && !inText : true) && isCombo(event, combo);
  const found = SHORTCUTS.find((one) => {
    const combos = one.keys[platformOf(mac)];
    const taken = combos.find(fits);
    return !combos.native && taken && (taken.length === 1 || one.inText || !inText);
  });
  if (!found || (dialogOpen && !found.inDialog)) return null;
  // A held key repeats zoom only.
  if (event.repeat && !found.action.startsWith('zoom-')) return null;
  return found.action;
}

function inTextField(target) {
  if (FIELDS.some((tag) => target.closest(tag))) return true;
  const editable = target.closest('[contenteditable]');
  return Boolean(editable) && editable.getAttribute('contenteditable') !== 'false';
}

// Menus and popovers carry both marks; a tooltip has no `data-layer`.
const holdsKeys = (doc) =>
  Boolean(doc.body.querySelector('dialog[open]') ?? doc.body.querySelector('.layer[data-layer]'));

const running = new WeakMap(); // doc → { actions, mac }, for the shortcuts window

/** What `createShortcuts` runs on `doc`: no action without it. */
export const runningOn = (doc) => running.get(doc) ?? { actions: {}, mac: false };

/** Runs `actions[action]` for each shortcut pressed on `doc`, until the returned stop is called. */
export function createShortcuts({ doc, win, store, actions }) {
  const mac = isMac(win.navigator);
  const mine = { actions, mac };
  running.set(doc, mine);
  function keydown(event) {
    const action = matchKey(event, {
      mac,
      inText: inTextField(event.target),
      dialogOpen: holdsKeys(doc),
      // Settings that are not read count as on.
      single: store.get().settings?.ui?.singleKeyShortcuts !== false,
    });
    if (typeof actions[action] !== 'function') return;
    event.preventDefault();
    actions[action]();
  }
  doc.addEventListener('keydown', keydown);
  return () => {
    doc.removeEventListener('keydown', keydown);
    if (running.get(doc) === mine) running.delete(doc);
  };
}
