// The sidebar: the pages, the projects with their counts, the host line and the two view toggles.
import { counts } from '../../entities/session/index.js';
import { h, icon } from '../../shared/index.js';
import { createHostBox } from './host.js';
import { createNav } from './nav.js';
import { createProjects } from './projects.js';
import { addButton, createPrefs, createSlot } from './tools.js';

export { addProject, attempt } from './parts.js';

/** Below this width the rail is forced. */
const NARROW = '(max-width: 56.25rem)';
const TOO_NARROW = 'The window is too narrow for the full sidebar.';
const LATER = 'Comes with a host update';

/** The button of `ui.pageWidth`; a host that lacks the key cannot save it. */
function widthView(pageWidth) {
  if (pageWidth === 'full') return { label: 'Compact width', icon: 'compress', why: null };
  return { label: 'Full width', icon: 'expand', why: pageWidth === undefined ? LATER : null };
}

/** The project rows of `state`, or null while there is no snapshot. */
function rowsOf({ snapshot, route }, total) {
  if (!total) return null;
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
function frameOf({ rail, width, nav, projects, add, host }) {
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
  );
}

/**
 * The sidebar over `store`: `el`, `toggle()` between full and rail, and `stop()`. `saveSettings(patch)` rejects a save
 * the host refused; `say(text)` speaks to the page's live region. It follows the route through the store, and `router`
 * is not needed: its links are addresses.
 */
export function createSidebar({ store, bridge, saveSettings, say, win }) {
  const narrow = win.matchMedia(NARROW);
  const nav = createNav();
  const projects = createProjects();
  const host = createHostBox();
  const prefs = createPrefs({ save: saveSettings, say, redraw: () => draw() });
  const shown = () => (narrow.matches ? 'rail' : prefs.of(store.get().settings?.ui).sidebar);
  function toggle() {
    if (narrow.matches) say(TOO_NARROW);
    else prefs.choose('sidebar', shown() === 'rail' ? 'full' : 'rail');
  }
  const rail = createSlot({ say, onPress: toggle });
  const pageWidth = () => prefs.of(store.get().settings?.ui).pageWidth;
  const otherWidth = () => (pageWidth() === 'full' ? 'compact' : 'full');
  const width = createSlot({ say, onPress: () => prefs.choose('pageWidth', otherWidth()) });
  const el = frameOf({ rail, width, nav, projects, add: addButton({ bridge, say }), host });

  function draw() {
    const state = store.get();
    const total = counts(state.snapshot);
    const isRail = shown() === 'rail';
    el.className = isRail ? 'side side-rail' : 'side';
    rail.draw({
      label: isRail ? 'Expand sidebar' : 'Collapse sidebar',
      icon: 'panel',
      why: narrow.matches ? TOO_NARROW : null,
    });
    width.draw(widthView(pageWidth()));
    nav.draw({ page: state.route.page, needsYou: total?.needsYou ?? 0 });
    projects.draw(rowsOf(state, total));
    host.draw({ state: state.link.state, version: state.shell?.version ?? null });
  }

  draw();
  const off = store.subscribe(draw);
  narrow.addEventListener('change', draw);
  return {
    el,
    toggle,
    stop() {
      off();
      narrow.removeEventListener('change', draw);
      prefs.stop();
    },
  };
}
