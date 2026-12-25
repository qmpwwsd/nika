// The sidebar: the pages, the projects with their counts, the host line and the two view toggles.
import { counts } from '../../entities/session/index.js';
import { button, h, icon } from '../../shared/index.js';
import { createHostBox } from './host.js';
import { createNav } from './nav.js';
import { nameTip } from './parts.js';
import { createProjects } from './projects.js';
import { addButton, createSlot } from './tools.js';

export { linkWords } from './host.js';
export { addProject, attempt } from './parts.js';
export { createPrefs } from './tools.js';

/** Below this width the rail is forced. */
const NARROW = '(max-width: 56.25rem)';
const TOO_NARROW = 'The window is too narrow for the full sidebar.';
const LATER = 'Comes with a host update';
const NOT_LOADED = 'The settings are not loaded yet.';
const SHORTCUTS = 'Keyboard shortcuts';

/** The button at the foot that opens the shortcuts window. */
function shortcutsButton(onPress) {
  // The button goes along: a click does not focus it in every webview, and the focus goes back to it.
  const onClick = (event) => onPress(event.currentTarget);
  const el = button({ label: SHORTCUTS, icon: 'keyboard', iconOnly: true, kind: 'quiet', onClick });
  el.className = `${el.className} side-shortcuts`;
  return el;
}

/** The button of `ui.pageWidth`; before the settings are read, and on a host that lacks the key, nothing is saved. */
function widthView(pageWidth, loaded) {
  if (pageWidth === 'full') return { label: 'Compact width', icon: 'compress', why: null };
  const missing = pageWidth === undefined ? LATER : null;
  return { label: 'Full width', icon: 'expand', why: loaded ? missing : NOT_LOADED };
}

/** The project rows of `state`: null without a snapshot, 'unreadable' when it names none because it could not. */
function rowsOf({ snapshot, route }, total) {
  if (!total) return null;
  if (!snapshot.sessions_readable && total.projects === 0) return 'unreadable';
  return snapshot.groups
    .filter((group) => group.kind === 'project')
    .map(({ key, name }) => ({
      key,
      name,
      ...total.groups.get(key),
      current: route.page === 'projects' && route.id === key,
    }));
}

/** The nodes of the sidebar. */
function frameOf({ rail, width, nav, projects, add, host, keys }) {
  const names = h('span', { class: 'side-name' }, h('strong', { text: 'nika' }), h('span', { text: 'Local' }));
  const logo = h('span', { class: 'side-logo' }, icon('logo', { size: 24 }));
  const tools = h('div', { class: 'side-tools' }, rail.el, width.el);
  const section = h('div', { class: 'side-section-head' }, projects.title, add);
  return h(
    'div',
    { class: 'side' },
    h('div', { class: 'side-head' }, logo, names, tools),
    h('div', { class: 'side-scroll' }, nav.el, section, projects.body),
    host.el,
    keys,
  );
}

/**
 * The sidebar over `store`: `el`, `toggle()` between full and rail, and `stop()`. `prefs` holds the user's choices
 * that are not saved yet (see createPrefs; whoever made it stops it); `say(text)` speaks to the page's live region. It
 * follows the route through the store, and `router` is not needed: its links are addresses. `onShortcuts` opens the
 * window of the shortcuts; without it there is no button for it.
 */
export function createSidebar({ store, bridge, prefs, say, win, onShortcuts = null }) {
  const narrow = win.matchMedia(NARROW);
  const nav = createNav();
  const projects = createProjects();
  const host = createHostBox();
  const shown = () => (narrow.matches ? 'rail' : prefs.of(store.get().settings?.ui).sidebar);
  function toggle() {
    if (narrow.matches) say(TOO_NARROW, { seen: true });
    else prefs.choose('sidebar', shown() === 'rail' ? 'full' : 'rail');
  }
  const rail = createSlot({ say, onPress: toggle });
  const pageWidth = () => prefs.of(store.get().settings?.ui).pageWidth;
  const otherWidth = () => (pageWidth() === 'full' ? 'compact' : 'full');
  const width = createSlot({ say, onPress: () => prefs.choose('pageWidth', otherWidth()) });
  const add = addButton({ bridge, say });
  const keys = onShortcuts && shortcutsButton(onShortcuts);
  const el = frameOf({ rail, width, nav, projects, add, host, keys });

  function draw() {
    const state = store.get();
    const total = counts(state.snapshot);
    const isRail = shown() === 'rail';
    el.className = isRail ? 'side side-rail' : 'side';
    rail.draw({
      label: isRail ? 'Expand sidebar' : 'Collapse sidebar',
      icon: 'panel',
      why: narrow.matches ? TOO_NARROW : null,
      rail: isRail,
    });
    width.draw({ ...widthView(pageWidth(), Boolean(state.settings)), rail: isRail });
    nameTip(add, 'Add a project', isRail);
    if (keys) nameTip(keys, SHORTCUTS, isRail);
    nav.draw({ page: state.route.page, needsYou: total?.needsYou ?? 0, rail: isRail });
    projects.draw({ rows: rowsOf(state, total), rail: isRail });
    host.draw({ state: state.link.state, version: state.shell?.version ?? null });
  }

  draw();
  const off = store.subscribe(draw);
  prefs.subscribe(draw);
  narrow.addEventListener('change', draw);
  return {
    el,
    toggle,
    stop() {
      off();
      narrow.removeEventListener('change', draw);
    },
  };
}
