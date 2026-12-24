// How the row of a session is shown: the colour, the words and the icon of its state.

const STATES = Object.freeze({
  attention: { status: 'attention', label: 'Needs you', icon: 'alert' },
  waiting: { status: 'waiting', label: 'Waiting', icon: 'clock' },
  working: { status: 'working', label: 'Working', icon: 'activity' },
  ended: { status: 'ended', label: 'Ended', icon: 'stop' },
  unseen: { status: 'ended', label: 'Not seen yet', icon: 'eye' },
});
const FAILED = Object.freeze({ status: 'failed', label: 'Failed', icon: 'x' });
const UNKNOWN = Object.freeze({ status: 'ended', label: 'Unknown', icon: 'stop' });

/** The statuses whose word a project row says: its counts already tell the other two. */
const SAID = Object.freeze({ failed: FAILED, working: STATES.working, waiting: STATES.waiting });

/** The word of `status` in a project row, or '' for none. */
export function statusWord(status) {
  return Object.hasOwn(SAID, status) ? SAID[status].label.toLowerCase() : '';
}

/** `{ status, label, icon }` of `row`. A failed agent wins over the state of its row. */
export function stateView({ state, agent }) {
  if (agent?.status === 'failed') return { ...FAILED };
  return { ...(Object.hasOwn(STATES, state) ? STATES[state] : UNKNOWN) };
}
