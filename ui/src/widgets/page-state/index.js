// What a page says when it cannot show its content, and the banner over one that shows old content. The words are
// written here once.
import { button, disable, h, icon, safeText, word } from '../../shared/index.js';

const BUSY = 'Working…';
const ROLES = Object.freeze({ info: 'status', warn: 'status', error: 'alert' });

const isCount = (value) => Number.isSafeInteger(value) && value >= 0;

function ends(agents) {
  if (!isCount(agents)) return 'the agents that run now';
  return agents === 1 ? '1 agent' : `${agents} agents`;
}

const NOT_RUNNING = {
  title: "nika's host is not running",
  words: ['Your agents run inside the host. Start it to see them.'],
  action: "Start nika's host",
};

const OFFLINE = new Map([
  [
    'not-nika',
    {
      title: 'Another nika install runs the host',
      words: ['It stops when no agent runs and nothing uses it.'],
      action: 'Try again',
    },
  ],
  [
    'no-program',
    { title: 'The nika program is missing next to this app', words: ['Install nika again.'], action: null },
  ],
  ['setup', { title: 'nika cannot read its own folders', words: [], action: 'Try again' }],
]);

const offlineOf = (reason) => OFFLINE.get(reason) ?? NOT_RUNNING;

// `words` gives the children of the paragraph; `title` and `action` are fixed or come from the detail.
const STATES = Object.freeze({
  loading: { title: 'Loading', words: ({ text }) => [text ?? 'Reading your sessions.'] },
  empty: { title: 'Nothing here yet', words: ({ text }) => [text], action: ({ action }) => action },
  stale: { title: 'Live updates are not arriving', words: () => ['What you see may be old.'] },
  error: {
    title: 'Could not load this page',
    words: ({ code, text }) => [text ?? `The host answered with an error (${word(code) ?? 'internal'}).`],
    action: 'Try again',
  },
  unreadable: {
    title: "Claude's session folder cannot be read",
    words: () => [
      'nika shows no sessions until it can. Run ',
      h('code', { text: 'nika doctor' }),
      ' in a terminal to see why.',
    ],
    action: 'Try again',
  },
  // The words and the button depend on the reason the link gave; any other reason reads as not running.
  offline: {
    title: ({ reason }) => offlineOf(reason).title,
    words: ({ reason }) => offlineOf(reason).words,
    action: ({ reason }) => offlineOf(reason).action,
  },
  partial: {
    title: 'Part of the list is missing',
    words: ({ missing }) => [
      missing === 1
        ? '1 entry could not be read and is not shown.'
        : `${missing} entries could not be read and are not shown.`,
    ],
  },
  mismatch: {
    title: 'nika was updated',
    words: ({ agents }) => [`Restart the host to use this version. This ends ${ends(agents)}.`],
    action: 'Restart the host…',
  },
  'no-projects': {
    title: 'Add your first project',
    words: () => ['Pick a folder with a git repository. nika lists the Claude sessions in it.'],
    action: 'Add a project',
  },
  'no-claude': {
    title: 'Claude Code was not found',
    words: () => ['Install Claude Code, then try again.'],
    action: 'Try again',
  },
  untrusted: {
    title: 'This folder is not trusted yet',
    words: () => ['Open it once in Claude Code and accept the trust question.'],
  },
});

/** `{ title, words, action }` of the state `kind`. */
export function stateText(kind, detail = {}) {
  if (!Object.hasOwn(STATES, kind)) throw new TypeError(`state: ${kind}`);
  const { title, words, action = null } = STATES[kind];
  const of = (value) => (typeof value === 'function' ? value(detail) : value);
  return { title: of(title), words: words(detail), action: of(action) };
}

/** The banner's line: the title, then the words when there are any. */
export const bannerText = ({ title, words }) => (words.length ? `${title}. ${words.join('')}` : `${title}.`);

const clean = (texts) => [...new Set((texts ?? []).map((text) => safeText(text, 500)))];

/**
 * What the app has to tell of a migration: the notes, the warnings under "Details", and OK. Null without a note.
 * `busy` is the promise of the press that still runs, or false.
 */
export function noticesBanner({ notices, warnings, onOk, busy = false }) {
  const told = clean(notices);
  if (told.length === 0) return null;
  const notes = told.map((text) => h('p', { text }));
  const more = clean(warnings);
  const details =
    more.length > 0 && h('details', null, h('summary', { text: 'Details' }), ...more.map((text) => h('p', { text })));
  return h(
    'div',
    { class: 'banner banner-info banner-notices', role: 'status' },
    icon('info', { size: 20 }),
    h('div', { class: 'banner-text' }, notes, details),
    actionButton({ label: 'OK', onClick: onOk, busy, kind: 'plain' }),
  );
}

/** A button that waits for what `onClick` returns, and takes no second press until then. */
function actionButton({ label, onClick, busy = false, kind }) {
  const press = (pressed) => {
    const ready = disable(pressed, { label, why: BUSY });
    // Who asked for the action says what a refusal means; here both ends only free the button.
    new Promise((resolve) => resolve(onClick?.())).then(ready, ready);
  };
  const el = button({ label, kind, onClick: (event) => press(event.currentTarget) });
  // `busy` may be the promise of the press that still runs: the button is free when that ends.
  if (busy) {
    const ready = disable(el, { label, why: BUSY });
    busy.then?.(ready, ready);
  }
  return el;
}

function skeleton() {
  const rows = [1, 2, 3].map(() => h('div', { class: 'skeleton-row' }));
  return h('div', { class: 'skeleton', 'aria-hidden': 'true' }, rows);
}

/** The state `kind` in the place of a page's content. */
export function pageState(kind, { onAction, detail, busy = false } = {}) {
  const { title, words, action } = stateText(kind, detail);
  const loading = kind === 'loading';
  return h(
    'section',
    { class: `page-state page-state-${kind}`, 'aria-busy': loading ? 'true' : null },
    h('h2', { text: title }),
    h('p', null, words),
    loading && skeleton(),
    action && actionButton({ label: action, onClick: onAction, busy, kind: 'primary' }),
  );
}

/** The state of every page that has no content of its own yet. */
export const laterPage = (text = 'This page comes with a later version of nika.') =>
  pageState('empty', { detail: { text, action: null } });

/** A line over the page: `{ kind, icon, text, action: { label, onClick, busy } | null }`. */
export function banner({ kind, icon: name, text, action = null }) {
  if (!Object.hasOwn(ROLES, kind)) throw new TypeError(`banner: ${kind}`);
  return h(
    'div',
    { class: `banner banner-${kind}`, role: ROLES[kind] },
    icon(name, { size: 20 }),
    h('p', { class: 'banner-text', text }),
    action && actionButton({ ...action, kind: 'plain' }),
  );
}
