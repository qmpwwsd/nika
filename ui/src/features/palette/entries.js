// What the command palette can open or do, from the snapshot, the settings and the actions of the page.
import { PAGES, SETTINGS_PAGES } from '../../entities/site/index.js';
import { parseRoute, routeHref, safeText } from '../../shared/index.js';

const THEMES = [
  ['dark', 'Use the dark theme'],
  ['light', 'Use the light theme'],
  ['system', 'Follow the system theme'],
];

const entry = (id, kind, label, icon, run, detail = '') => ({ id, kind, label, detail, icon, run });

function places(go) {
  const open = (page, id) => () => go(routeHref(page, id));
  return [
    ...PAGES.map((page) => entry(`page:${page.id}`, 'page', page.title, page.icon, open(page.id))),
    ...SETTINGS_PAGES.map((page) =>
      entry(`setting:${page.id}`, 'setting', `Settings: ${page.title}`, page.icon, open('settings', page.id)),
    ),
  ];
}

/** The actions whose function is there. Without settings there is no theme to change, and the one that is on has none. */
function deeds(settings, { theme, sidebar, shortcuts }) {
  const action = (id, label, icon, fn, run) =>
    typeof fn === 'function' ? [entry(id, 'action', label, icon, run)] : [];
  const others = settings ? THEMES.filter(([name]) => name !== settings.ui?.theme) : [];
  return [
    ...others.flatMap(([name, label]) => action(`theme:${name}`, label, 'eye', theme, () => theme(name))),
    ...action('sidebar', 'Show or hide the sidebar', 'panel', sidebar, () => sidebar()),
    ...action('shortcuts', 'Keyboard shortcuts', 'keyboard', shortcuts, (opener) => shortcuts(opener)),
  ];
}

/** The projects that have a page, with their folder. */
function projects(snapshot, go) {
  const whole = (value) => safeText(value, Number.POSITIVE_INFINITY);
  return (snapshot?.groups ?? [])
    .filter((group) => group.kind === 'project' && parseRoute(routeHref('projects', group.key)).known)
    .map(({ key, name, dir }) => {
      const open = () => go(routeHref('projects', key));
      const folder = typeof dir === 'string' ? whole(dir) : '';
      // A name with nothing left to show gives way to the folder.
      const label = whole(name);
      return entry(`project:${key}`, 'project', label || folder, 'folder', open, label ? folder : '');
    });
}

/**
 * `[{ id, kind, label, detail, icon, run }]`: the pages, the pages of Settings, the actions and the projects. `actions`
 * holds `go(href)`, `theme(name)`, `sidebar()` and `shortcuts(opener)`; `run(opener)` calls one of them.
 */
export function entries({ snapshot, settings, actions }) {
  return [...places(actions.go), ...deeds(settings, actions), ...projects(snapshot, actions.go)];
}
