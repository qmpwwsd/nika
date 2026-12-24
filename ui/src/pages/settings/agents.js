// Agents: how many run at once, and how a session opens.
import { h } from '../../shared/index.js';
import { segmentedRow, stepperRow } from '../../widgets/settings-rows/index.js';

const LIMIT = 'limits.maxAgents';
const LIMIT_HINT = 'A project runs at most three times this, never more than 24';

const VIEWS = [
  { value: 'chat', label: 'Chat' },
  { value: 'split', label: 'Split' },
  { value: 'terminal', label: 'Terminal' },
];

/** The hint with what a project runs at most now. */
function limitHint(draft) {
  const each = draft.get(LIMIT);
  return Number.isInteger(each) ? `${LIMIT_HINT} (now ${Math.min(3 * each, 24)}).` : LIMIT_HINT;
}

function render({ draft }) {
  const rows = [
    stepperRow({ title: 'Agents per orchestrator', hint: limitHint, path: LIMIT, min: 1, max: 8, draft }),
    segmentedRow({
      title: 'Default session view',
      hint: 'How a session opens',
      path: 'ui.sessionView',
      options: VIEWS,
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

export const agents = Object.freeze({ render });
