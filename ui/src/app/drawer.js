// Draws what main holds: the banner of a lost link, the page's title and the page or the state in its place. The
// banner and the body are drawn apart, so a banner that comes, goes or changes its words leaves the page as it is.
import { frameState, snapshotState } from '../entities/host/index.js';
import { h, setChildren } from '../shared/index.js';
import { banner, pageState, stateText } from '../widgets/page-state/index.js';
import { addProject, attempt } from '../widgets/sidebar/index.js';

const BANNER_ICONS = { offline: 'power', mismatch: 'refresh', stale: 'alert' };
const BROKEN = 'Something in nika went wrong while drawing it.';
const KINDS = { 'first-run': 'no-projects' };

/** What the button of each state does. */
const ACTIONS = {
  offline: ({ bridge }) => bridge.call('ping'),
  mismatch: ({ bridge }) => bridge.window('restart-host'),
  'first-run': addProject,
  unreadable: ({ retry }) => retry(),
  error: ({ retry }) => retry(),
};

/**
 * What to draw over `page`: `banner` is the lost link over old data, or null; `shown` is the state in the place of the
 * content, or 'ready'; `code` is that of a refused first read.
 */
function viewOf(store, page) {
  const state = frameState(store);
  const { link, snapshot, settings, failed, behind } = store.get();
  const down = state === 'offline' || state === 'mismatch';
  // Old data is the sessions, or what a page without them shows: the settings, and what a save of them said.
  const old = Boolean(snapshot) || (!page.sessions && settings !== null);
  // Over a link that is there, data that stopped coming is said too.
  const missed = behind === 'missed' && link.state === 'online' && snapshot ? 'stale' : null;
  const over = down && old ? state : missed;
  const under = over ? (snapshot ? snapshotState(snapshot) : 'ready') : state;
  // Without any data a lost or a first link concerns every page.
  const everywhere = (down && !over) || (under === 'loading' && link.state === 'connecting');
  const shown = under !== 'ready' && (everywhere || page.sessions) ? under : 'ready';
  const code = shown === 'loading' && link.state === 'online' ? (failed['snapshot.get'] ?? null) : null;
  return { banner: over, shown: code ? 'error' : shown, code };
}

/** The words of the banner or state `kind` that names the number of agents or a lost link. */
const wordsOf = (kind, detail) => (kind ? stateText(kind, detail).words.join('') : '');

function bannerOf(view, detail, act, busy) {
  if (!view.banner) return null;
  const { title, words, action } = stateText(view.banner, detail);
  return banner({
    kind: 'warn',
    icon: BANNER_ICONS[view.banner],
    text: `${title}. ${words.join('')}`,
    action: action && { label: action, onClick: act(view.banner), busy: busy(view.banner) },
  });
}

/** `{ el, stop }` of the page, or of the state in its place. */
function bodyOf(view, page, { ctx, detail, act, busy }) {
  if (view.shown !== 'ready') {
    const state = pageState(KINDS[view.shown] ?? view.shown, {
      detail: { ...detail, code: view.code },
      onAction: act(view.shown),
      busy: busy(view.shown),
    });
    return { el: state, stop: null };
  }
  const made = page.render(ctx);
  return made instanceof Node ? { el: made, stop: null } : made;
}

/** `bodyOf`, or the error state with `again` as its button when drawing the page throws. */
function safeBodyOf(view, page, given, again) {
  try {
    return bodyOf(view, page, given);
  } catch (error) {
    globalThis.reportError?.(error);
    return { el: pageState('error', { detail: { text: BROKEN }, onAction: again }), stop: null };
  }
}

/** What the banner and the body are made of: each is drawn anew only when its key changes. */
function keysOf(route, page, view, detail) {
  const words = view.shown === 'mismatch' ? wordsOf(view.shown, detail) : '';
  return {
    banner: JSON.stringify([view.banner, wordsOf(view.banner, detail)]),
    body: JSON.stringify([route.page, page.ownsId ? null : route.id, view.shown, view.code, words]),
  };
}

/** The title of the lost link that `view` shows, or ''. It is said: a banner that arrives whole may not be read. */
function lostTitle(view, detail) {
  const lost = view.banner ?? (view.shown === 'offline' || view.shown === 'mismatch' ? view.shown : null);
  return lost ? stateText(lost, detail).title : '';
}

/** Replaces the banner alone, above `heading`. */
function swapBanner(over, next, heading) {
  if (over && next) over.replaceWith(next);
  else if (next) heading.before(next);
  else over.remove();
}

/**
 * What the buttons of the states run. `act(state)` is the press; `busy(state)` is the promise of one that still runs,
 * or false, so a button drawn anew meanwhile stays busy.
 */
function createActions({ ctx, retry, speak }) {
  const running = new Map();
  const act = (state) => () => {
    const done = attempt(speak, () => ACTIONS[state]?.({ ...ctx, say: speak, retry }));
    running.set(state, done);
    done.then(() => running.delete(state));
    return done;
  };
  return { act, busy: (state) => running.get(state) ?? false };
}

/**
 * Draws into `main` and speaks with `speak` (see createSpeaker). `draw(route)` returns the new heading, or null when
 * the page under the title stays; `stop()` ends the page.
 */
export function createDrawer({ doc, pages, main, speak, ctx, retry }) {
  let drawn = { banner: null, body: null };
  let over = null;
  let body = null;
  let heading = null;
  let spoken = '';
  let saidAt = '';
  let stopped = false;
  const { act, busy } = createActions({ ctx, retry, speak });

  /** Draws the title and the page or state under it, after the banner that is there. */
  function drawBody(route, view, detail) {
    const page = pages[route.page];
    body?.stop?.();
    // Gone before the next one is made: a page that throws must not be stopped twice.
    body = null;
    heading = h('h1', { tabindex: '-1', text: page.title });
    body = safeBodyOf(view, page, { ctx: { ...ctx, say: speak }, detail, act, busy }, () => {
      drawn = { ...drawn, body: null };
      draw(route);
    });
    setChildren(main, over, heading, body.el);
  }

  function draw(route) {
    if (stopped) return null;
    const page = pages[route.page];
    const view = viewOf(ctx.store, page);
    const detail = { agents: ctx.store.get().link.agents };
    const keys = keysOf(route, page, view, detail);
    const changed = keys.body !== drawn.body;
    if (!changed && keys.banner === drawn.banner) return null;
    const held = doc.activeElement;
    const inside = Boolean(held) && main.contains(held);
    const next = keys.banner === drawn.banner ? over : bannerOf(view, detail, act, busy);
    drawn = keys;
    if (changed) {
      over = next;
      drawBody(route, view, detail);
    } else {
      swapBanner(over, next, heading);
      over = next;
    }
    const title = lostTitle(view, detail);
    // New data on the same address leaves the answer of an action said.
    const at = `${route.page}/${route.id ?? ''}`;
    // Another page takes the answer of the last one away; a lost link is said when it changes, not on each page.
    if (changed && at !== saidAt) speak('');
    if (title !== spoken) speak.state(title);
    spoken = title;
    saidAt = at;
    // Focus stays where it is, unless what held it is gone.
    if (inside && !held.isConnected) heading.focus();
    return changed ? heading : null;
  }

  return {
    draw,
    stop() {
      stopped = true;
      body?.stop?.();
    },
  };
}
