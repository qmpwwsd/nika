// Notifications: the desktop alerts.
import { rowsOf, toggleRow } from '../../widgets/settings-rows/index.js';

function render({ draft }) {
  return rowsOf([
    toggleRow({ title: 'Needs you', hint: 'An agent waits for your answer', path: 'notifications.needsYou', draft }),
    toggleRow({
      title: 'Workflow failed',
      hint: 'A workflow stopped with an error',
      path: 'notifications.workflowFailed',
      draft,
    }),
  ]);
}

export const notifications = Object.freeze({ render });
