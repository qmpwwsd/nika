// The window "Keyboard shortcuts": the rows of the list that have a handler, per group.
import { button, h, openDialog, routeHref } from '../../shared/index.js';
import { keyName, platformOf, runningOn } from './keys.js';
import { SHORTCUTS } from './list.js';

const opened = new WeakMap(); // doc → the dialog

/** `{ group → { label → entries } }` of the entries whose action runs. */
function rowsOf(actions) {
  const groups = new Map();
  for (const one of SHORTCUTS) {
    if (typeof actions[one.action] !== 'function') continue;
    if (!groups.has(one.group)) groups.set(one.group, new Map());
    const rows = groups.get(one.group);
    rows.set(one.label, [...(rows.get(one.label) ?? []), one]);
  }
  return groups;
}

/** The keys of `entries`: one `kbd` per key; "or" between two ways, a comma between two actions. */
function keysOf(entries, mac) {
  const combo = (keys) =>
    h(
      'span',
      { class: 'shortcuts-combo' },
      keys.map((key) => h('kbd', null, keyName(key))),
    );
  const ways = (one) => one.keys[platformOf(mac)].flatMap((keys, i) => [i > 0 && ' or ', combo(keys)]);
  return entries.flatMap((one, i) => [i > 0 && ', ', ways(one)]);
}

function tableOf(group, rows, mac) {
  const head = ['Action', 'Keys'].map((title) => h('th', { scope: 'col' }, title));
  const body = [...rows].map(([label, entries]) =>
    h('tr', null, h('td', null, label), h('td', null, keysOf(entries, mac))),
  );
  return h(
    'table',
    { class: 'shortcuts-table' },
    h('caption', null, group),
    h('thead', null, h('tr', null, head)),
    h('tbody', null, body),
  );
}

/**
 * Opens the window, or gives the one that is open: `{ el, close() }`. It lists what `createShortcuts` runs on `doc`,
 * and "Change in Settings" goes there over `router`. The focus goes back to `opener`.
 */
export function openShortcuts({ doc, store, router, opener }) {
  const current = opened.get(doc);
  if (current?.el.isConnected) return current;
  const { actions, mac } = runningOn(doc);
  const on = store.get().settings?.ui?.singleKeyShortcuts !== false;
  const body = [
    [...rowsOf(actions)].map(([group, rows]) => tableOf(group, rows, mac)),
    h('p', null, `Single-key shortcuts are ${on ? 'on' : 'off'}.`),
  ];
  let dialog = null;
  const change = () => {
    // Closed first: the focus it gives back must not take it from the new page.
    dialog.close();
    router.go(routeHref('settings', 'general'));
  };
  const buttons = [
    button({ label: 'Change in Settings', onClick: change }),
    button({ label: 'Close', onClick: () => dialog.close() }),
  ];
  dialog = openDialog({ doc, title: 'Keyboard shortcuts', body, actions: buttons, opener });
  opened.set(doc, dialog);
  return dialog;
}
