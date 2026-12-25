// The top bar over the content: search, the count pills and a place for the bell.
import { lastKnown } from '../../entities/host/index.js';
import { badge, counts } from '../../entities/session/index.js';
import { button, h, routeHref } from '../../shared/index.js';

const SEARCH = 'Search or run a command';

/** The words of the pill of `total` with each number written by `write`, or null for no pill. */
const PILLS = {
  needs({ needsYou }, write) {
    return needsYou > 0 ? `${write(needsYou)} need${needsYou === 1 ? 's' : ''} you` : null;
  },
  working({ working, workingProjects }, write) {
    if (working === 0) return null;
    const projects = `${write(workingProjects)} project${workingProjects === 1 ? '' : 's'}`;
    return `${write(working)} working${workingProjects > 0 ? ` · ${projects}` : ''}`;
  },
};

/**
 * What a pill shows and what it is called, or null. The shown numbers stop at "99+"; the name starts with the shown
 * words (speech control goes by them) and then holds the whole number.
 */
function viewOf(kind, total) {
  const text = total && PILLS[kind](total, badge);
  if (!text) return null;
  const count = kind === 'needs' ? total.needsYou : total.working;
  return { text, name: text === PILLS[kind](total, String) ? text : `${text}, ${count} in all` };
}

/** The pill of `kind` in a place that stays, so the pills keep their order. `draw(view, stale)` changes it in place. */
function createPill(kind, onGone) {
  const words = h('span', null);
  const dot = kind === 'needs' && h('span', { class: 'pill-dot', 'aria-hidden': 'true' });
  const link = h('a', { href: routeHref('agents') }, dot, words);
  const slot = h('span', { class: 'topbar-slot' });
  function draw(view, stale) {
    if (!view) {
      const held = document.activeElement === link;
      link.remove();
      if (held) onGone();
      return;
    }
    link.className = `pill pill-${kind}${stale ? ' pill-stale' : ''}`;
    link.setAttribute('aria-label', stale ? `${view.name}, last known` : view.name);
    if (stale) link.setAttribute('title', 'Last known');
    else link.removeAttribute('title');
    if (words.textContent !== view.text) words.textContent = view.text;
    if (slot.firstElementChild !== link) slot.append(link);
  }
  return { slot, draw };
}

/** The button of the command palette, with `hint` (`{ text, aria }`, or null) of its shortcut beside it. */
function searchButton(onSearch, hint) {
  const el = button({ label: SEARCH, icon: 'search', onClick: () => onSearch() });
  el.className = `${el.className} topbar-search`;
  if (hint) {
    el.setAttribute('aria-keyshortcuts', hint.aria);
    el.querySelector('.btn-face').append(h('span', { class: 'topbar-hint', 'aria-hidden': 'true' }, hint.text));
  }
  return el;
}

/**
 * The header over `store`: `{ el, stop() }`. The search button is there only with `onSearch`, and `bell` is an element
 * of the caller's. `onGone` is called when the pill that had focus goes away. Its links are addresses, so no router.
 */
export function createTopbar({ store, onSearch = null, searchHint = null, bell = null, onGone = () => {} }) {
  const needs = createPill('needs', onGone);
  const working = createPill('working', onGone);
  const search = onSearch && searchButton(onSearch, searchHint);
  const el = h('header', null, search, h('div', { class: 'topbar-pills' }, needs.slot, working.slot), bell);
  let drawn;
  function draw() {
    const state = store.get();
    const total = counts(state.snapshot);
    const views = [viewOf('needs', total), viewOf('working', total)];
    const stale = lastKnown(state);
    const key = JSON.stringify([views, stale]);
    if (key === drawn) return;
    drawn = key;
    needs.draw(views[0], stale);
    working.draw(views[1], stale);
    // Without anything in it the header takes no room.
    el.className = search || bell || views.some(Boolean) ? 'topbar topbar-on' : 'topbar';
  }
  draw();
  return { el, stop: store.subscribe(draw) };
}
