// The places of the page, in the order they are listed: the sidebar and the command palette name them from here.

const list = (rows) => Object.freeze(rows.map(([id, title, icon]) => Object.freeze({ id, title, icon })));

/** The pages of the routes. The page modules are a layer above: ui/test keeps these titles and icons equal to theirs. */
export const PAGES = list([
  ['dashboard', 'Dashboard', 'dashboard'],
  ['projects', 'Projects', 'folder'],
  ['agents', 'Agents', 'bot'],
  ['workflows', 'Workflows', 'workflow'],
  ['activity', 'Activity', 'activity'],
  ['reports', 'Reports', 'reports'],
  ['notifications', 'Notifications', 'bell'],
  ['settings', 'Settings', 'settings'],
]);

/** The pages of Settings; each `id` is the second part of its route. */
export const SETTINGS_PAGES = list([
  ['general', 'General', 'settings'],
  ['models', 'Models & effort', 'cpu'],
  ['permissions', 'Permissions', 'shield'],
  ['agents', 'Agents', 'bot'],
  ['compact', 'Auto-compact', 'compress'],
  ['notifications', 'Notifications', 'bell'],
  ['integrations', 'Integrations', 'link'],
  ['terminal', 'Terminal', 'terminal'],
  ['about', 'About', 'info'],
]);
