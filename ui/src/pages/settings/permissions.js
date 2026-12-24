// Permissions: the mode nika starts agents with. Bypass is never offered.
import { h, icon, select, setChildren } from '../../shared/index.js';
import { followRow, optionKeeper, row, switchOf } from '../../widgets/settings-rows/index.js';

/** The modes that have words, with their icon; a mode that is not here, bypass among them, is not offered. */
const MODES = {
  default: ['Default', 'shield'],
  manual: ['Manual', 'eye'],
  acceptEdits: ['Accept edits', 'pencil'],
  plan: ['Plan', 'map'],
  auto: ['Auto', 'zap'],
  dontAsk: ["Don't ask", 'check'],
};
const PATH = 'permissionMode';
const HINT = 'The mode of every agent nika starts';
const AUTO = 'A classifier approves actions without asking you.';

const known = (mode) => Object.hasOwn(MODES, mode);

/** The options over `modes`, null before they are read; those of `held` (saved, chosen) that they lack come first. */
function optionsOf(modes, held) {
  const offered = (modes ?? []).filter(known);
  const first = [...new Set(held)].filter((mode) => known(mode) && !offered.includes(mode));
  return [...first, ...offered].map((mode) => {
    const lacking = modes && first.includes(mode);
    return { value: mode, label: lacking ? `${MODES[mode][0]} (not in the list)` : MODES[mode][0] };
  });
}

/** The select of the modes, with the chosen mode's icon and colour beside it. */
function modeControl({ draft, store }) {
  const onChange = (mode) => draft.set(PATH, mode);
  const pick = select({ label: 'Default mode', options: [], value: null, onChange });
  const keep = optionKeeper(pick);
  const mark = h('span', { class: 'set-mode-mark' });
  const el = h('div', { class: 'set-mode' }, mark, pick.el);

  function set(value) {
    keep(optionsOf(store.get().modes, [store.get().settings?.permissionMode, value]));
    pick.set(value);
    mark.className = known(value) ? `set-mode-mark set-mode-${value}` : 'set-mode-mark';
    setChildren(mark, known(value) && icon(MODES[value][1]));
  }

  return { el, target: pick.target, set, setOff: pick.setOff };
}

function modeRow(ctx) {
  const { draft, store } = ctx;
  const hint = () => (draft.get(PATH) === 'auto' ? `${HINT}. ${AUTO}` : HINT);
  const made = row({ title: 'Default mode', path: PATH, draft, hint, control: modeControl(ctx) });
  return followRow(made, store, (state) => [state.modes, state.settings?.permissionMode]);
}

function render(ctx) {
  const bypass = switchOf({ title: 'Allow bypass', on: false, disabled: true });
  const rows = [
    modeRow(ctx),
    row({ title: 'Allow bypass', hint: 'Needs the sandbox switch (after 1.0)', control: bypass }),
  ];
  const el = h(
    'div',
    { class: 'set-rows' },
    rows.map((one) => one.el),
  );
  return { el, rows };
}

export const permissions = Object.freeze({ render });
