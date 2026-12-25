// Auto-compact: when a long session is summed up. With it off the other rows stay, greyed, with their values.
import { rowsOf, savedSelectRow, stepperRow, toggleRow } from '../../widgets/settings-rows/index.js';
import { sizeOf } from './models.js';

const ENABLED = 'compaction.enabled';
const PCT = 'compaction.pct';
const WINDOW = 'compaction.window';
const OFF = 'Auto-compact is off';
const LOW = 50;
const HIGH = 95;
const STEP = 5;
const WINDOWS = [
  { value: 200_000, label: '200K' },
  { value: 400_000, label: '400K' },
  { value: 1_000_000, label: '1M' },
  { value: 'model', label: "The model's own" },
];

/** A percentage in words; one that no step gives can only be a saved one. */
function percent(value) {
  const stepped = value >= LOW && value <= HIGH && value % STEP === 0;
  return stepped ? `${value} %` : `${value} % (saved)`;
}

/** Where a session is compacted, as the two choices say it now. */
function resultLine(draft) {
  const pct = draft.get(PCT);
  const window = draft.get(WINDOW);
  if (!Number.isFinite(pct)) return '';
  if (window === 'model') return `Compacts at ${pct} % of the model's window.`;
  const size = sizeOf(window);
  return size ? `Compacts at ${sizeOf((pct * window) / 100)} of ${size}.` : '';
}

function render({ draft, store }) {
  const why = () => (draft.get(ENABLED) === false ? OFF : null);
  return rowsOf([
    toggleRow({ title: 'Auto-compact', hint: 'Claude compacts before the context is full', path: ENABLED, draft }),
    stepperRow({
      title: 'Compact at',
      hint: resultLine,
      path: PCT,
      min: LOW,
      max: HIGH,
      step: STEP,
      format: percent,
      why,
      draft,
    }),
    savedSelectRow({
      title: 'Context window',
      hint: 'The size the percentage counts from',
      path: WINDOW,
      choices: WINDOWS,
      saved: (settings) => settings?.compaction?.window,
      nameOf: (value) => sizeOf(value) ?? String(value),
      why,
      draft,
      store,
    }),
  ]);
}

export const compact = Object.freeze({ render });
