// The Settings page: the line under its title, the list of sections beside one panel, and the save bar. It follows its
// own section, so the frame draws it once; the edits live in the draft of the window.
import { h, icon, routeHref, scoped, select, setChildren, tablist } from '../../shared/index.js';
import { pageState } from '../../widgets/page-state/index.js';
import { attempt } from '../../widgets/sidebar/index.js';
import { createSaveBar } from './bar.js';
import { createNotes } from './notes.js';
import { pageOf, SECTIONS } from './sections.js';

const INTRO = "Defaults for every project. A project's own settings win over these.";
const READING = 'Reading your settings.';
const BROKEN = 'Something in nika went wrong while drawing it.';

const stopRows = (rows) => {
  for (const row of rows) row.stop();
};

/** The list of sections: the tabs, and the select that takes their place on a narrow window. */
function createList({ sections, onPick }) {
  const tabs = tablist({
    label: 'Sections',
    tabs: sections.map(({ id, title, icon: name }) => ({ id, label: title, icon: name })),
    current: sections[0].id,
    vertical: true,
    onSelect: onPick,
  });
  const pick = select({
    label: 'Section',
    options: sections.map(({ id, title }) => ({ value: id, label: title })),
    value: sections[0].id,
    onChange: onPick,
  });
  const picker = h('div', { class: 'set-pick' }, h('span', { 'aria-hidden': 'true', text: 'Section' }), pick.el);
  const el = h('div', { class: 'set-nav' }, tabs.el, picker);
  const options = [...pick.el.querySelectorAll('option')];

  return {
    el,
    show(id) {
      tabs.select(id);
      pick.set(id);
    },
    /** Marks the sections that hold one of `paths`. */
    mark(paths) {
      for (const [i, { id, title, paths: own }] of sections.entries()) {
        const dirty = own.some((path) => paths.includes(path));
        tabs.setMark(id, dirty ? [icon('pencil', { size: 14 }), 'Unsaved'] : null);
        options[i].textContent = dirty ? `${title} (unsaved)` : title;
      }
    },
  };
}

/** The panel of one section; `show(id)` draws it anew. */
function createPanel({ sections, ctx }) {
  const el = h('section', { class: 'set-panel', role: 'tabpanel' });
  let rows = [];
  let heading = null;
  let shown = null;

  function show(id) {
    const section = sections.find((one) => one.id === id);
    stopRows(rows);
    const made = section.render(ctx);
    rows = made.rows;
    shown = id;
    heading = h('h2', { tabindex: '-1', text: section.title });
    el.setAttribute('aria-label', section.title);
    setChildren(el, heading, section.sub && h('p', { class: 'set-sub', text: section.sub }), made.el);
  }

  return {
    el,
    show,
    shown: () => shown,
    focusHeading: () => heading?.focus(),
    rowOf: (path) => rows.find((row) => row.path === path),
    /** Whether the section of `path` draws a row for it. */
    hasRow(path) {
      if (pageOf(path, sections) === shown) return rows.some((row) => row.path === path);
      const made = sections.find((one) => one.id === pageOf(path, sections)).render(ctx);
      const found = made.rows.some((row) => row.path === path);
      stopRows(made.rows);
      return found;
    },
    stop: () => stopRows(rows),
  };
}

/** The section of the address `route`, or the first one. */
const sectionOf = (sections, route) => sections.find((one) => one.id === route.id)?.id ?? sections[0].id;

/** The ways to a section: from the list, to the row of a path, and by the address. */
function createMover({ sections, router, panel, list }) {
  function open(id) {
    if (panel.shown() === id) return;
    panel.show(id);
    list.show(id);
  }

  /** Goes to the section `id` from here: the address follows, the focus stays. */
  function pick(id) {
    open(id);
    router.replace(routeHref('settings', id));
  }

  /** Shows the row of `path` and puts the focus on it. */
  function reveal(path) {
    const id = pageOf(path, sections);
    if (id && id !== panel.shown()) pick(id);
    const row = panel.rowOf(path);
    if (row) row.focus();
    else panel.focusHeading();
  }

  /** A section reached another way than by the tabs: its title takes the focus. */
  function follow(route) {
    if (route.page !== 'settings') return;
    const id = sectionOf(sections, route);
    if (id === panel.shown()) return;
    open(id);
    panel.focusHeading();
  }

  return { open, pick, reveal, follow };
}

/** The list, the panel, the notes and the bar over settings that are there: `{ el, stop() }`. */
function createLayout({ ctx, sections }) {
  const { draft, store, router, bridge, readShell, win, say } = ctx;
  const panel = createPanel({ sections, ctx: { draft, store, bridge, readShell, say } });
  const notes = createNotes();
  const list = createList({ sections, onPick: (id) => mover.pick(id) });
  const mover = createMover({ sections, router, panel, list });
  const bar = createSaveBar({
    draft,
    store,
    save: ctx.saveSettings,
    say,
    win,
    sections,
    reveal: mover.reveal,
    hasRow: panel.hasRow,
    focusHome: panel.focusHeading,
  });
  const main = h('div', { class: 'set-main' }, notes.el, panel.el);
  const el = h('div', { class: 'set-ready' }, h('div', { class: 'set-layout' }, list.el, main), bar.el);

  mover.open(sectionOf(sections, router.current()));
  notes.draw(store.get());
  list.mark(draft.changed());
  const offDraft = draft.subscribe(() => list.mark(draft.changed()));
  const offStore = store.subscribe((state) => notes.draw(state));
  const offRoute = router.subscribe(mover.follow);

  return {
    el,
    focusHeading: panel.focusHeading,
    stop() {
      offDraft();
      offStore();
      offRoute();
      bar.stop();
      panel.stop();
    },
  };
}

/** What to show for the settings of `state`: 'ready', 'loading' or the code of a refused read. */
const modeOf = ({ settings, failed }) => (settings ? 'ready' : (failed['settings.get'] ?? 'loading'));

/** The state in the place of the sections. */
function stateOf(mode, ctx) {
  if (mode === 'loading') return pageState('loading', { detail: { text: READING } });
  const onAction = () => attempt(ctx.say, ctx.readSettings);
  return pageState('error', { detail: { code: mode }, onAction });
}

/** `{ el, stop() }` of the Settings page. */
export function renderSettings(ctx) {
  const { store } = ctx;
  const sections = ctx.sections ?? SECTIONS;
  const body = h('div', { class: 'set-body' });
  const el = h('div', { class: 'page-settings' }, h('p', { class: 'set-intro', text: INTRO }), body);
  let mode = null;
  let layout = null;

  /** The layout over the settings, or null and the error state when drawing a section throws. */
  function layoutOrError() {
    const scope = scoped(ctx);
    try {
      const made = createLayout({ ctx: scope.ctx, sections });
      scope.keep();
      return made;
    } catch (error) {
      scope.end();
      globalThis.reportError?.(error);
      const onAction = () => {
        mode = null;
        draw();
      };
      setChildren(body, pageState('error', { detail: { text: BROKEN }, onAction }));
      return null;
    }
  }

  function draw() {
    const next = modeOf(store.get());
    if (next === mode) return;
    mode = next;
    const held = el.contains(document.activeElement);
    layout?.stop();
    layout = null;
    if (next !== 'ready') setChildren(body, stateOf(next, ctx));
    else {
      layout = layoutOrError();
      if (layout) setChildren(body, layout.el);
    }
    if (!held) return;
    // Without the sections the focus goes to the title of the page: what had it is gone.
    if (layout) layout.focusHeading();
    else el.closest('main')?.querySelector('h1')?.focus();
  }

  draw();
  const off = store.subscribe(draw);
  return {
    el,
    stop() {
      off();
      layout?.stop();
    },
  };
}
