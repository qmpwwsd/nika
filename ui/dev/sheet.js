// Every shared control in every state, every icon and every token, for a look in a browser:
//   node ui/dev/preview.js, then /dev/sheet.html
// The paths from the root exist only when the page is served.
import {
  applyTheme,
  attachTooltips,
  button,
  chip,
  createMenu,
  createPopover,
  field,
  h,
  ICONS,
  icon,
  openDialog,
  segmented,
  select,
  stepper,
  tablist,
  toggle,
} from '/shared/index.js';
import { banner, pageState } from '/widgets/page-state/index.js';

// The sheet's own layout and swatches, as a constructed sheet: the CSP allows no inline style.
const own = new CSSStyleSheet();
document.adoptedStyleSheets = [own];
const addRule = (rule) => own.insertRule(rule, own.cssRules.length);
addRule('main { padding: var(--sp-6); }');
addRule('.row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--sp-3); margin-bottom: var(--sp-3); }');
addRule('.cell { display: flex; flex-direction: column; align-items: center; gap: var(--sp-1); min-width: 6rem; }');
addRule('.swatch { width: 4rem; height: 2rem; border: 1px solid var(--border-control); }');

const row = (...children) => h('div', { class: 'row' }, children);
const section = (title, ...rows) => h('section', null, h('h2', null, title), rows);

function buttons() {
  const kinds = ['plain', 'primary', 'danger', 'danger-fill', 'quiet'];
  const rows = kinds.map((kind) =>
    row(
      h('span', { class: 'cell' }, kind),
      button({ label: 'Start', icon: 'plus', kind }),
      button({ label: 'Small', kind, size: 'sm' }),
      button({ label: `${kind} settings`, icon: 'settings', kind, iconOnly: true }),
      button({ label: 'Disabled', kind, disabled: true }),
      button({ label: 'Disabled', kind, disabled: true, why: 'No project yet' }),
    ),
  );
  return section('Buttons (hover, press and Tab to see those states)', rows);
}

function switches() {
  return section(
    'Switches',
    row(
      toggle({ label: 'On', on: true }).el,
      toggle({ label: 'Off', on: false }).el,
      toggle({ label: 'On, disabled', on: true, disabled: true }).el,
      toggle({ label: 'Off, disabled', on: false, disabled: true, why: 'Set by the project' }).el,
    ),
  );
}

function choices() {
  const options = [
    { value: 'list', label: 'List', icon: 'reports' },
    { value: 'map', label: 'Map', icon: 'map' },
    { value: 'all', label: 'All' },
  ];
  const tabs = [
    { id: 'a', label: 'Sessions', count: 3 },
    { id: 'b', label: 'Agents', count: 120, mark: 'needs you' },
    { id: 'c', label: 'Reports' },
  ];
  return section(
    'Segments and tabs',
    row(
      segmented({ label: 'View', options, value: 'list' }).el,
      segmented({ label: 'Disabled view', options, value: 'map', disabled: true }).el,
    ),
    row(tablist({ label: 'Pages', tabs, current: 'a' }).el),
    row(tablist({ label: 'Side pages', tabs, current: 'b', vertical: true }).el),
  );
}

function fields() {
  return section(
    'Fields',
    row(
      field({ label: 'Name', hint: 'Lowercase letters and digits', value: 'nika', maxLength: 48 }).el,
      field({ label: 'Folder', error: 'This folder is already a project' }).el,
    ),
  );
}

function selects() {
  const options = [
    { value: 'a', label: 'First', group: 'Latest' },
    { value: 'b', label: 'Second', group: 'Older' },
  ];
  return section(
    'Select and stepper',
    row(
      select({ label: 'Model', options, value: 'a' }).el,
      stepper({ label: 'Compact at', value: 80, min: 50, max: 95, step: 5, unit: ' %' }).el,
    ),
  );
}

function chips() {
  const statuses = ['attention', 'waiting', 'working', 'ended', 'failed'];
  return section('Chips', row(statuses.map((status) => chip({ status }))));
}

function dialogs() {
  const open = button({ label: 'Open dialog', onClick: () => show() });
  function show() {
    let shown = null;
    const close = () => shown.close();
    shown = openDialog({
      doc: document,
      title: 'End the session?',
      body: h('p', null, 'Claude stops and the pane stays.'),
      actions: [
        button({ label: 'Cancel', onClick: close }),
        button({ label: 'End session', kind: 'danger-fill', onClick: close }),
      ],
      opener: open,
    });
  }
  return section('Dialog', row(open));
}

/** A menu, a menu with a disabled item, a popover and two tooltips, one of them long. */
function floating() {
  const items = [
    { id: 'open', label: 'Open', icon: 'folder' },
    { id: 'rename', label: 'A very long name of an action that does not fit on one line of this menu' },
    { id: 'end', label: 'End session', icon: 'x', danger: true },
  ];
  const off = { id: 'resume', label: 'Resume', disabled: true, why: 'The session still runs in its pane' };
  const menu = (label, list) => {
    const opener = button({ label });
    createMenu({ doc: document, win: window, button: opener, label, items: list, onPick: () => {} });
    return opener;
  };
  const more = button({ label: 'Popover' });
  createPopover({
    doc: document,
    win: window,
    button: more,
    label: 'Popover',
    render: ({ close }) => [h('p', null, 'Not modal.'), button({ label: 'Done', onClick: () => close() })],
  });
  const settings = button({ label: 'Settings', icon: 'settings', iconOnly: true });
  settings.setAttribute('data-tip', 'Settings');
  const long = button({ label: 'Long tooltip' });
  long.setAttribute('data-tip', `Says more than the name. ${'long'.repeat(70)}`);
  return row(menu('Menu', items), menu('Menu with a disabled item', [off, ...items]), more, settings, long);
}

function floatingSection() {
  const open = button({ label: 'Open dialog with menus', onClick: () => show() });
  function show() {
    let shown = null;
    shown = openDialog({
      doc: document,
      title: 'Menus in a dialog',
      body: floating(),
      actions: [button({ label: 'Close', onClick: () => shown.close() })],
      opener: open,
    });
  }
  return section('Menus, popovers and tooltips', floating(), row(open));
}

function icons() {
  const cells = Object.keys(ICONS).map((name) => h('span', { class: 'cell' }, icon(name, { size: 24 }), name));
  const sizes = [14, 16, 20, 24].map((size) => h('span', { class: 'cell' }, icon('bot', { size }), size));
  return section('Icons', row(cells), row(sizes));
}

function states() {
  const onAction = () => new Promise((resolve) => setTimeout(resolve, 1500));
  const details = {
    empty: { text: 'This page comes with a later version of nika.', action: null },
    error: { code: 'internal' },
    mismatch: { agents: 3 },
  };
  const kinds = ['loading', 'empty', 'error', 'unreadable', 'offline', 'mismatch'];
  kinds.push('no-projects', 'no-claude', 'untrusted');
  const all = kinds.map((kind) => [h('h3', null, kind), pageState(kind, { onAction, detail: details[kind] })]);
  const banners = [
    ['info', 'info'],
    ['warn', 'power'],
    ['error', 'alert'],
  ].map(([kind, name]) =>
    banner({ kind, icon: name, text: `A ${kind} banner over old data.`, action: { label: 'Act', onClick: onAction } }),
  );
  return section('Page states', all, banners);
}

/** The custom properties of every rule of `sheets`, imported ones included. */
function tokenNames(rules, found = new Set()) {
  for (const rule of rules) {
    if (rule.styleSheet) tokenNames(rule.styleSheet.cssRules, found);
    else if (rule.cssRules?.length) tokenNames(rule.cssRules, found);
    for (const name of rule.style ?? []) if (name.startsWith('--')) found.add(name);
  }
  return found;
}

function tokens() {
  const names = [...document.styleSheets].reduce((found, sheet) => tokenNames(sheet.cssRules, found), new Set());
  const computed = getComputedStyle(document.documentElement);
  const cells = [...names].map((name, i) => {
    const value = computed.getPropertyValue(name).trim();
    const colour = CSS.supports('color', value);
    if (colour) addRule(`.swatch-${i} { background: var(${name}); }`);
    const swatch = colour && h('span', { class: `swatch swatch-${i}` });
    return h('span', { class: 'cell' }, swatch, name, h('small', null, value));
  });
  return section('Tokens (values as of the last load)', row(cells));
}

const themes = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];
const themeSwitch = segmented({
  label: 'Theme',
  options: themes,
  value: 'system',
  onChange: (theme) => applyTheme(document, theme),
});

document
  .getElementById('sheet')
  .append(
    h('h1', null, 'Controls'),
    themeSwitch.el,
    buttons(),
    switches(),
    choices(),
    fields(),
    selects(),
    chips(),
    dialogs(),
    floatingSection(),
    states(),
    icons(),
    tokens(),
  );

attachTooltips({ doc: document, win: window });
