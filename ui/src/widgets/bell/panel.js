// The content of the bell's popover. It is built at each open and changed in place while open, so the focus stays.
import { button, chip, h, setChildren, tablist } from '../../shared/index.js';

const SHOW_ALL = '#/notifications';
const SETTINGS = '#/settings/notifications';
const CAUGHT_UP = "You're all caught up.";
const NO_DATA = 'nika has no data from the host yet.';

/** The tabs, and which items each one lists. */
const TABS = [
  { id: 'all', label: 'All', holds: () => true },
  { id: 'unread', label: 'Unread', holds: (item, read) => !read.has(item.id) },
  { id: 'needs', label: 'Needs you', holds: (item) => item.kind === 'needs-you' },
];

/** A key for each item: its id and how often that id came before it, so that two rows with one id stay two. */
function keysOf(items) {
  const seen = new Map();
  return items.map(({ id }) => {
    const nth = seen.get(id) ?? 0;
    seen.set(id, nth + 1);
    return JSON.stringify([id, nth]);
  });
}

/** The row of the item `id`: built once, `update` writes what it shows. */
function createRow(key, id, onPick) {
  const name = h('span', { class: 'bell-name' });
  const project = h('span', { class: 'bell-project' });
  const text = h('span', { class: 'bell-text' });
  const time = h('span', { class: 'bell-time' });
  const unread = h(
    'span',
    { class: 'bell-unread' },
    h('span', { class: 'bell-dot', 'aria-hidden': 'true' }),
    h('span', { class: 'visually-hidden' }, 'Unread'),
  );
  const top = h('span', { class: 'bell-top' }, unread, chip({ status: 'attention' }), name, time);
  const el = h('button', { class: 'bell-row', type: 'button', onclick: () => onPick(id) }, top, project, text);
  const li = h('li', null, el);
  function write(node, words) {
    if (node.textContent === words) return;
    node.textContent = words;
    node.setAttribute('title', words);
  }
  function update(item, { read, when }) {
    write(name, item.title);
    write(project, item.project);
    write(text, item.text);
    time.textContent = when(item.at);
    unread.hidden = read;
  }
  return { key, li, el, update };
}

/** The list of the rows. `show` keeps the rows that stay, moves what moved and keeps the focus in the list. */
function createList({ doc, onPick, fallback }) {
  const ul = h('ul', { class: 'bell-list' });
  const empty = h('p', { class: 'bell-empty' });
  const el = h('div', { class: 'bell-panel', role: 'tabpanel' });
  let rows = [];

  function show(items, details) {
    const held = rows.findIndex((row) => row.el === doc.activeElement);
    const known = new Map(rows.map((row) => [row.key, row]));
    const keys = keysOf(items);
    const next = items.map((item, i) => {
      const row = known.get(keys[i]) ?? createRow(keys[i], item.id, onPick);
      row.update(item, { read: details.read.has(item.id), when: details.when });
      return row;
    });
    // Read before the list changes: the row that followed the focused one and stays.
    const after = held < 0 ? [] : rows.slice(held + 1);
    const was = held < 0 ? null : rows[held];
    const same = next.length === rows.length && next.every((row, i) => row === rows[i]);
    rows = next;
    if (!same)
      setChildren(
        ul,
        rows.map((row) => row.li),
      );
    empty.textContent = details.hasData ? CAUGHT_UP : NO_DATA;
    const content = rows.length > 0 ? ul : empty;
    if (el.firstElementChild !== content) setChildren(el, content);
    if (!was) return;
    // A moved element loses the focus in a browser.
    const target = rows.includes(was) ? was : after.find((row) => rows.includes(row));
    if (!target) fallback();
    else if (doc.activeElement !== target.el) target.el.focus();
  }

  return { el, show };
}

function createFooter(go) {
  const all = h('a', { href: SHOW_ALL }, 'Show all notifications');
  all.addEventListener('click', (event) => {
    event.preventDefault();
    go(SHOW_ALL);
  });
  const settings = button({
    label: 'Notification settings',
    icon: 'settings',
    kind: 'quiet',
    iconOnly: true,
    onClick: () => go(SETTINGS),
  });
  settings.setAttribute('data-tip', 'Notification settings');
  return h('div', { class: 'bell-foot' }, all, settings);
}

/** The tabs, with their counts as marks: a mark can change while the tab stays. */
function createTabs(onSelect) {
  const list = tablist({ label: 'Which notifications', tabs: TABS, current: 'all', onSelect });
  const buttons = () => list.el.querySelectorAll('[role="tab"]');
  return {
    el: list.el,
    count(counts) {
      for (const [i, { id }] of TABS.entries()) list.setMark(id, counts ? String(counts[i]) : null);
    },
    focus: (id) => buttons()[TABS.findIndex((tab) => tab.id === id)].focus(),
  };
}

/** Enables or disables a button that has no reason to show. */
function setOff(el, off) {
  el.disabled = off;
  if (off) el.setAttribute('aria-disabled', 'true');
  else el.removeAttribute('aria-disabled');
}

/** The line under the heading. Without data there is no number to give. */
function summary({ hasData, unread, needsYou, stale }) {
  if (!hasData) return 'Nothing known yet';
  const needs = `${needsYou} need${needsYou === 1 ? 's' : ''} you`;
  return `${unread} unread · ${needs}${stale ? ' · last known' : ''}`;
}

/**
 * `{ el, draw(view) }`. A view is `{ hasData, items, read, unread, needsYou, stale, when(at) }`. `onPick(id)` hears of a row,
 * `onReadAll()` of the button, `go(href)` of the links, `onTab()` of another tab.
 */
export function createPanel({ doc, onPick, onReadAll, onTab, go }) {
  let chosen = 'all';
  let view = null;
  const tabs = createTabs((id) => {
    chosen = id;
    draw(view);
    onTab();
  });
  const line = h('p', { class: 'bell-line' });
  const readAll = button({ label: 'Mark all read', kind: 'quiet', size: 'sm', onClick: onReadAll });
  const list = createList({ doc, onPick, fallback: () => tabs.focus(chosen) });
  const head = h('div', { class: 'bell-head' }, h('h2', { class: 'bell-title' }, 'Notifications'), readAll, line);
  const el = h('div', { class: 'bell' }, head, tabs.el, list.el, createFooter(go));

  function draw(next) {
    view = next;
    const { hasData, items, read, unread, when } = view;
    line.textContent = summary(view);
    tabs.count(hasData ? TABS.map((tab) => items.filter((item) => tab.holds(item, read)).length) : null);
    const tab = TABS.find((one) => one.id === chosen);
    list.el.setAttribute('aria-label', tab.label);
    // Before the button is disabled, or the focus it holds is lost.
    if (unread === 0 && doc.activeElement === readAll) tabs.focus(chosen);
    setOff(readAll, unread === 0);
    list.show(
      items.filter((item) => tab.holds(item, read)),
      { read, when, hasData },
    );
  }

  return { el, draw };
}
