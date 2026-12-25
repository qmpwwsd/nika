// General: appearance, page width and startup. Start at login is the system's state, so it has no draft.
import { followRow, row, rowsOf, segmentedRow, switchOf, toggleRow } from '../../widgets/settings-rows/index.js';

const NOT_INSTALLED = 'Available in the installed app';
const WAITING = 'Working…';
const UNREADABLE = 'Could not read the login entry.';
const REFUSED = 'Could not change this.';
const UNREAD = 'Could not read the new state.';
const BAD_PATH = 'nika cannot start at login from a folder with a space or special character in its path.';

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

/**
 * The change that is out, by bridge (`keyOf`): it outlives its row, so that a second page makes no second call.
 * Not by store, which each drawing wraps anew.
 */
const OUT = new WeakMap();
const keyOf = ({ bridge, store }) => bridge ?? store;
/** What went wrong with the last change (`{ text, off }`), and the row on the page last drawn, by the same key. */
const FAILED = new WeakMap();
const DRAWN = new WeakMap();

/** Asks for the change and reads the state again. The words of what went wrong, or null. */
async function sendLogin({ store, bridge, readShell }, on) {
  let answer;
  try {
    answer = await bridge.window(on ? 'login-item-on' : 'login-item-off');
  } catch (error) {
    return error?.reason === 'login-path' ? BAD_PATH : REFUSED;
  }
  // The change's own answer holds the new state, so a refused read does not lose it.
  const told = typeof answer?.login_item === 'boolean';
  if (told) store.set({ shell: { ...store.get().shell, login_item: answer.login_item, login_error: false } });
  try {
    await readShell();
  } catch {
    return told ? null : UNREAD;
  }
  return null;
}

/** Shows what the shell says and changes it at once; a refusal puts the switch back. */
function loginRow(ctx) {
  const { store, say } = ctx;
  const key = keyOf(ctx);
  const title = 'Start at login';
  const item = () => store.get().shell?.login_item;
  let made = null;
  const control = switchOf({ title, on: item() === true, onChange: change });

  function draw() {
    // While a change is out the switch shows what was asked for.
    const out = OUT.get(key);
    control.set(out ? out.on : item() === true);
    made.redraw();
  }

  async function follow(out) {
    draw();
    await out.done;
    draw();
  }

  function forget() {
    FAILED.get(key)?.off();
    FAILED.delete(key);
  }

  /**
   * Keeps what went wrong for the row until the login item changes, and says it when the user is on another page by
   * then.
   */
  function tell(problem) {
    if (!problem) return;
    const at = item();
    const off = store.subscribe(() => {
      if (item() === at) return;
      forget();
      DRAWN.get(key)?.redraw();
    });
    FAILED.set(key, { text: problem, off });
    if (!DRAWN.get(key)?.el.isConnected) say?.(`${title}: ${problem}`, { seen: true });
  }

  function change(on) {
    if (OUT.has(key)) return;
    forget();
    const out = { on, done: sendLogin(ctx, on).finally(() => OUT.delete(key)) };
    out.done.then(tell);
    OUT.set(key, out);
    follow(out);
  }

  function why() {
    if (typeof item() === 'boolean') return OUT.has(key) ? WAITING : null;
    return store.get().shell?.login_error === true ? UNREADABLE : NOT_INSTALLED;
  }

  made = row({ title, hint: 'Opens nika when you sign in', control, why, error: () => FAILED.get(key)?.text ?? null });
  DRAWN.set(key, made);
  const drawn = {
    ...made,
    redraw: () => draw(),
  };
  if (OUT.has(key)) follow(OUT.get(key));
  return followRow(drawn, store, (state) => [state.shell?.login_item, state.shell?.login_error]);
}

function render(ctx) {
  const { draft } = ctx;
  return rowsOf([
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
  ]);
}

export const general = Object.freeze({ render });
