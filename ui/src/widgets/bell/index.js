// The bell of the top bar: how many things are unread, and the popover that lists what needs you.
import { lastKnown } from '../../entities/host/index.js';
import { badge } from '../../entities/session/index.js';
import { ago, button, createPopover, h } from '../../shared/index.js';
import { createPanel } from './panel.js';

const LABEL = 'Notifications';

/** The button with its badge; `draw(unread, stale)` writes both and the name. */
function createButton() {
  const el = button({ label: LABEL, icon: 'bell', iconOnly: true });
  el.className = `${el.className} bell-button`;
  const count = h('span', { class: 'bell-badge', 'aria-hidden': 'true' });
  el.querySelector('.btn-face').append(count);
  function draw(unread, stale) {
    const words = unread > 0 ? `${LABEL}, ${unread} unread` : LABEL;
    const name = stale ? `${words}, last known` : words;
    el.setAttribute('aria-label', name);
    el.setAttribute('data-tip', name);
    count.textContent = badge(unread);
    count.hidden = unread === 0;
  }
  return { el, draw };
}

/** Whether the link is lost over data. Without data there is nothing that was known before. */
const staleOf = (state) => state.snapshot !== null && lastKnown(state);

/** What the panel shows now; see createPanel. */
function viewOf({ store, inbox, clock }) {
  const state = store.get();
  const now = clock.now();
  return {
    hasData: state.snapshot !== null,
    items: inbox.items(),
    read: state.read,
    unread: inbox.unread(),
    needsYou: inbox.needsYou(),
    stale: staleOf(state),
    when: (at) => ago(at, now),
  };
}

/**
 * `{ el, stop() }`: the bell over `inbox`. It reads the link from `store`, goes with `router` and hears `clock` only
 * while the popover is open.
 */
export function createBell({ doc, win, store, inbox, router, clock }) {
  const face = createButton();
  let panel = null;
  let untick = null;
  const view = () => viewOf({ store, inbox, clock });
  const drawFace = () => face.draw(inbox.unread(), staleOf(store.get()));

  function draw() {
    drawFace();
    if (!popover.isOpen()) return;
    panel.draw(view());
    popover.place();
  }

  /** Closes the popover first: the new page's heading then takes the focus, or the bell keeps it. */
  function go(href) {
    popover.close();
    router.go(href);
  }

  function render() {
    panel = createPanel({
      doc,
      go,
      onPick(id) {
        inbox.markRead(id);
        go('#/agents');
      },
      onReadAll: () => inbox.markAllRead(),
      onTab: () => popover.place(),
    });
    panel.draw(view());
    untick = clock.subscribe(() => panel.draw(view()));
    return panel.el;
  }

  function onClose() {
    untick?.();
    untick = null;
  }

  const popover = createPopover({ doc, win, button: face.el, label: LABEL, render, onClose });
  const offInbox = inbox.subscribe(draw);
  const offStore = store.subscribe((state, prev) => {
    // A first snapshot with nothing in it changes no item, so the inbox says nothing of it.
    const first = prev.snapshot === null && state.snapshot !== null;
    if (state.link !== prev.link || state.behind !== prev.behind || first) draw();
  });
  drawFace();

  return {
    el: face.el,
    stop() {
      offInbox();
      offStore();
      popover.destroy();
    },
  };
}
