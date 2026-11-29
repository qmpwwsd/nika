// Pure helpers for the plugin rows (ps-view.js, ps.js): the A to Z order of ids, and the filter's count line and spoken note.
// No DOM and no requests, so test/plugin-view.test.js runs it in Node. 0.6.0 (PS, P2a): the old "Choose plugins" dialog's
// pluginView and pluginSave are gone with it. A plugin id is `name@marketplace` (src/ids.js PLUGIN_NAME); the server has already
// checked it, the page only renders it as text.

const lower = (s) => s.toLowerCase();
const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

/** A copy of `list` in A to Z order without regard to case (plain code-unit comparison, so it is the same on every machine). */
export function sortIds(list) {
  return [...list].sort((a, b) => cmp(lower(a), lower(b)) || cmp(a, b));
}

/** "<on> on · <n> installed", or with a filter "Showing <k> of <n> · <on> on". */
export function countText(view, query) {
  const { shown, total, on, installed } = view.counts;
  return String(query ?? '').trim() ? `Showing ${shown} of ${total} · ${on} on` : `${on} on · ${installed} installed`;
}

/** The sentence read out 400 ms after typing in the filter. */
export function filterNote(view) {
  const { shown } = view.counts;
  return shown === 0 ? 'No plugin matches' : `${shown} plugin${shown === 1 ? '' : 's'} shown`;
}
