// General: appearance, page width and startup. Start at login is the system's state, so it has no draft.
import { h } from '../../shared/index.js';
import { followRow, row, segmentedRow, switchOf, toggleRow } from '../../widgets/settings-rows/index.js';

const NOT_INSTALLED = 'Available in the installed app';
const WAITING = 'Working…';
const REFUSED = 'Could not change this.';

const THEMES = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];
const WIDTHS = [
  { value: 'full', label: 'Full width' },
  { value: 'compact', label: 'Compact' },
];
const DENSITIES = [
  { value: 'comfortable', label: 'Comfortable' },
  { value: 'compact', label: 'Compact' },
];
const RESTARTS = [
  { value: 'ask', label: 'Ask me' },
  { value: 'resume', label: 'Resume all' },
  { value: 'nothing', label: 'Do nothing' },
];

/** Shows what the shell says and changes it at once; a refusal puts the switch back. */
function loginRow({ store, bridge, readShell }) {
  const title = 'Start at login';
  const item = () => store.get().shell?.login_item;
  let pending = false;
  let failed = false;
  let made = null;
  const control = switchOf({ title, on: item() === true, onChange: change });

  function draw() {
    // While a change is out the switch shows what was asked for.
    if (!pending) control.set(item() === true);
    made.redraw();
  }

  async function change(on) {
    pending = true;
    failed = false;
    draw();
    try {
      await bridge.window(on ? 'login-item-on' : 'login-item-off');
      await readShell();
    } catch {
      failed = true;
    }
    pending = false;
    draw();
  }

  const why = () => (typeof item() !== 'boolean' ? NOT_INSTALLED : pending ? WAITING : null);
  const error = () => (failed ? REFUSED : null);
  made = row({ title, hint: 'Opens nika when you sign in', control, why, error });
  const follow = {
    ...made,
    redraw: () => draw(),
  };
  return followRow(follow, store, (state) => [state.shell?.login_item]);
}

function render(ctx) {
  const { draft } = ctx;
  const rows = [
    segmentedRow({ title: 'Theme', hint: 'Follows the system by default', path: 'ui.theme', options: THEMES, draft }),
    segmentedRow({
      title: 'Page width',
      hint: 'Full fills the window. Compact keeps a readable width.',
      path: 'ui.pageWidth',
      options: WIDTHS,
      draft,
    }),
    segmentedRow({ title: 'Density', hint: 'Row height in lists', path: 'ui.density', options: DENSITIES, draft }),
    toggleRow({
      title: 'Single-key shortcuts',
      hint: '? opens the shortcuts window. Turn off for speech input.',
      path: 'ui.singleKeyShortcuts',
      draft,
    }),
    loginRow(ctx),
    segmentedRow({
      title: 'After a restart',
      hint: 'What nika does with sessions that were running before the computer restarted',
      path: 'host.afterRestart',
      options: RESTARTS,
      draft,
    }),
  ];
  const el = h(
    'div',
    { class: 'set-rows' },
    rows.map((one) => one.el),
  );
  return { el, rows };
}

export const general = Object.freeze({ render });
