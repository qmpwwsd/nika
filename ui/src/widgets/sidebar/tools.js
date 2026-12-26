// The buttons of the sidebar and what the user chose with them.
import { button, disable, h, setChildren, UNREAD_WORDS, unanswered, unread } from '../../shared/index.js';
import { notify } from '../../shared/store.js';
import { addProject, attempt, nameTip, onChange } from './parts.js';

const NOT_SAVED = 'Could not save the setting. It is back as it was.';
const UNKNOWN = 'No answer yet. It is not known whether the setting was saved.';
const BUSY = 'Working…';

/**
 * The choices the host has not confirmed yet. `of(ui)` lays them over the saved `ui`. One save runs at a time, and
 * the last choice of each key wins; a refused save drops what it sent, not a later choice. Every `subscribe`d
 * function follows each change.
 */
export function createPrefs({ save, say }) {
  const listeners = new Set();
  let wanted = {};
  let saving = false;
  let stopped = false;

  // One that throws must not end the saving.
  const redraw = () => notify(listeners);

  async function run() {
    saving = true;
    while (Object.keys(wanted).length > 0) {
      const sent = { ...wanted };
      try {
        await save({ ui: sent });
      } catch (error) {
        const words = unread(error) ? UNREAD_WORDS : unanswered(error) ? UNKNOWN : NOT_SAVED;
        if (!stopped) say(words, { seen: true });
      }
      // Saved or refused: what was sent is settled, a choice made meanwhile is not.
      for (const [key, value] of Object.entries(sent)) if (wanted[key] === value) delete wanted[key];
      if (!stopped) redraw();
    }
    saving = false;
  }

  return {
    of: (ui) => ({ ...ui, ...wanted }),
    subscribe(fn) {
      listeners.add(fn);
    },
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
      listeners.clear();
    },
  };
}

/**
 * A place for an icon button whose words change. `draw({ label, icon, why, rail })` puts a new button there; with
 * `why` it cannot be used, and a press says the reason.
 */
export function createSlot({ say, onPress }) {
  const el = h('span', { class: 'side-slot' });
  const draw = onChange(({ label, icon, why, rail }) => {
    const held = el.contains(document.activeElement);
    const off = why !== null;
    const made = button({ label, icon, iconOnly: true, kind: 'quiet', disabled: off, why, onClick: onPress });
    if (off) made.addEventListener('click', () => say(why, { seen: true }));
    nameTip(made, label, rail);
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
    attempt(say, () => addProject({ bridge, say })).then(ready);
  };
  return button({ label, icon: 'plus', iconOnly: true, kind: 'quiet', size: 'sm', onClick });
}
