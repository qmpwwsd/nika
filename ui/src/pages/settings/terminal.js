// Terminal: what draws the terminal of a session, and its colours by name.
import { h } from '../../shared/index.js';
import { rowsOf, segmentedRow, selectRow } from '../../widgets/settings-rows/index.js';

const LATER = 'You see this once sessions open in nika (a later version).';
const ENGINES = [
  { value: 'xterm', label: 'xterm' },
  { value: 'ghostty', label: 'Ghostty' },
];
/** The host's themes. Their colours come with the terminal itself. */
const THEMES = [
  ['nika', 'nika default'],
  ['catppuccin-latte', 'Catppuccin Latte'],
  ['catppuccin-frappe', 'Catppuccin Frappé'],
  ['catppuccin-macchiato', 'Catppuccin Macchiato'],
  ['catppuccin-mocha', 'Catppuccin Mocha'],
  ['tokyo-night-night', 'Tokyo Night'],
  ['tokyo-night-storm', 'Tokyo Night Storm'],
  ['tokyo-night-moon', 'Tokyo Night Moon'],
  ['tokyo-night-day', 'Tokyo Night Day'],
].map(([value, label]) => ({ value, label }));

function render({ draft }) {
  const made = rowsOf([
    segmentedRow({
      title: 'Engine',
      hint: 'Takes effect when sessions open here',
      path: 'terminal.engine',
      options: ENGINES,
      draft,
    }),
    selectRow({ title: 'Colours', path: 'terminal.theme', options: THEMES, draft }),
  ]);
  made.el.append(h('p', { class: 'set-sub', text: LATER }));
  return made;
}

export const terminal = Object.freeze({ render });
