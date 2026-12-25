// Draws what main holds: the notes of a migration, the banner of a lost link, the page's title and the page or the
// state in its place. They are drawn apart, so a banner that comes, goes or changes its words leaves the page as it is.
import { frameState, snapshotState } from '../entities/host/index.js';
import { BUSY_WORDS, h, scoped, setChildren, unanswered } from '../shared/index.js';
import { banner, bannerText, noticesBanner, pageState, stateText } from '../widgets/page-state/index.js';
import { addProject, attempt } from '../widgets/sidebar/index.js';

const BANNER_ICONS = { offline: 'power', mismatch: 'refresh', stale: 'alert', partial: 'alert' };
const BROKEN = 'Something in nika went wrong while drawing it.';
const KINDS = { 'first-run': 'no-projects' };

const UNKNOWN_SEEN = 'No answer yet. It is not known whether it was marked as read.';
const UNREACHABLE_SEEN = "nika's host is not reachable. It will show again.";
const NOT_MARKED = 'nika could not mark it as read. It will show again.';
const LINK_REASONS = ['no-host', 'no-program', 'not-running', 'not-nika', 'setup', 'connecting'];

/** The words of a `notices.seen` that was refused, or null for one that has none of its own. */
function seenWords(error) {
  if (unanswered(error)) return UNKNOWN_SEEN;
  if (error?.code !== 'unavailable') return null;
  if (error.reason === 'busy') return BUSY_WORDS;
  return LINK_REASONS.includes(error.reason) ? UNREACHABLE_SEEN : NOT_MARKED;
}

/** Tells the host that the notes were shown; the banner stays unless it answers. */
function markSeen({ seeNotices, say }) {
  return seeNotices().catch((error) => {
    const words = seenWords(error);
    if (!words) throw error;
    say(words, { seen: true });
  });
}

/** What the button of each state does. */
const ACTIONS = {
  offline: ({ bridge }) => bridge.call('ping'),
  mismatch: ({ bridge }) => bridge.window('restart-host'),
  'first-run': addProject,
  unreadable: ({ retry }) => retry(),
  error: ({ retry }) => retry(),
  notices: markSeen,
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
  // Over a link that is there, data that stopped coming is said too, and else what could not be read.
  const online = link.state === 'online' && snapshot;
  const missed = online && behind === 'missed' ? 'stale' : null;
  const partial = online && store.get().missing > 0 ? 'partial' : null;
  const over = down && old ? state : (missed ?? partial);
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
    text: bannerText({ title, words }),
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
  const scope = scoped(given.ctx);
  try {
    const made = bodyOf(view, page, { ...given, ctx: scope.ctx });
    scope.keep();
    return made;
  } catch (error) {
    scope.end();
    globalThis.reportError?.(error);
    return { el: pageState('error', { detail: { text: BROKEN }, onAction: again }), stop: null };
  }
}

/** What the banner and the body are made of: each is drawn anew only when its key changes. */
function keysOf(route, page, view, detail) {
  const lost = view.shown === 'mismatch' || view.shown === 'offline';
  const words = lost ? [stateText(view.shown, detail).title, wordsOf(view.shown, detail)] : '';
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
 * The banner of the notes of a migration, at the top of `main` on every page. `draw()` draws it anew only when what it
 * says changed, and returns whether it did; `el()` is the element, or null.
 */
function createNoticesSlot({ main, store, act, busy }) {
  let el = null;
  let key = JSON.stringify([[], []]);
  return {
    el: () => el,
    draw() {
      const { notices, warnings } = store.get();
      const next = JSON.stringify([notices ?? [], warnings ?? []]);
      if (next === key) return false;
      key = next;
      const made = noticesBanner({ notices, warnings, onOk: act('notices'), busy: busy('notices') });
      if (el && made) el.replaceWith(made);
      // Before the first page is drawn main is empty, and drawing it puts the banner in.
      else if (made) main.firstElementChild?.before(made);
      else el?.remove();
      el = made;
      return true;
    },
  };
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
  const notes = createNoticesSlot({ main, store: ctx.store, act, busy });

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
    setChildren(main, notes.el(), over, heading, body.el);
  }

  function draw(route) {
    if (stopped) return null;
    const page = pages[route.page];
    const view = viewOf(ctx.store, page);
    const { link, missing } = ctx.store.get();
    const detail = { agents: link.agents, reason: link.reason, missing };
    const keys = keysOf(route, page, view, detail);
    const changed = keys.body !== drawn.body;
    const held = doc.activeElement;
    const inside = Boolean(held) && main.contains(held);
    const noted = notes.draw();
    if (!changed && keys.banner === drawn.banner) {
      if (noted && inside && !held.isConnected) heading?.focus();
      return null;
    }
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
