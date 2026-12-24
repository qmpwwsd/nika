// The buttons of the sidebar and what the user chose with them.
import { button, disable, h, setChildren } from '../../shared/index.js';
import { addProject, attempt, onChange } from './parts.js';

const NOT_SAVED = 'Could not save the sidebar setting. The sidebar is back as it was.';
const BUSY = 'Working…';

/**
 * The choices the host has not confirmed yet. `of(ui)` lays them over the saved `ui`. One save runs at a time, and
 * the last choice wins; a refused one drops them all. `redraw` follows every change.
 */
export function createPrefs({ save, say, redraw }) {
  let wanted = {};
  let saving = false;
  let stopped = false;

  async function run() {
    saving = true;
    while (Object.keys(wanted).length > 0) {
      const sent = { ...wanted };
      try {
        await save({ ui: sent });
      } catch {
        if (!stopped) say(NOT_SAVED);
        wanted = {};
        break;
      }
      for (const [key, value] of Object.entries(sent)) if (wanted[key] === value) delete wanted[key];
    }
    saving = false;
    if (!stopped) redraw();
  }

  return {
    of: (ui) => ({ ...ui, ...wanted }),
    choose(key, value) {
      if (stopped) return;
      say('');
      wanted[key] = value;
      redraw();
      if (!saving) run();
    },
    stop() {
      stopped = true;
      wanted = {};
    },
  };
}

/**
 * A place for an icon button whose words change. `draw({ label, icon, why })` puts a new button there; with `why` it
 * cannot be used, and a press says the reason.
 */
export function createSlot({ say, onPress }) {
  const el = h('span', { class: 'side-slot' });
  const draw = onChange(({ label, icon, why }) => {
    const held = el.contains(document.activeElement);
    const off = why !== null;
    const made = button({ label, icon, iconOnly: true, kind: 'quiet', disabled: off, why, onClick: onPress });
    if (off) made.addEventListener('click', () => say(why));
    setChildren(el, made);
    if (held) made.focus();
  });
  return { el, draw };
}

/** The "Add a project" button: busy until the folder picker answers. */
export function addButton({ bridge, say }) {
  const label = 'Add a project';
  const onClick = (event) => {
    const ready = disable(event.currentTarget, { label, why: BUSY });
    attempt(say, () => addProject({ bridge })).then(ready);
  };
  return button({ label, icon: 'plus', iconOnly: true, kind: 'quiet', size: 'sm', onClick });
}
