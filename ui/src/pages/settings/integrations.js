// Integrations: Remote Control and how long attachments stay.
import { rowsOf, savedSelectRow, textRow, toggleRow } from '../../widgets/settings-rows/index.js';

// The host's rule for a prefix (`is_rc_prefix`), or empty.
const PREFIX = /^([a-z0-9][a-z0-9-]{0,19})?$/;
const PREFIX_PROBLEM = 'Lower-case letters, digits and hyphens only, 20 at most. It cannot start with a hyphen.';

const days = (count) => (count === 1 ? '1 day' : `${count} days`);
const KEEP = [1, 7, 30].map((value) => ({ value, label: days(value) }));

function render({ draft, store }) {
  return rowsOf([
    toggleRow({
      title: 'Remote Control',
      hint: 'New agents can be steered from claude.ai',
      path: 'remoteControl.enabled',
      draft,
    }),
    // No maxLength: a browser would cut a pasted name without a word.
    textRow({
      title: 'Name prefix',
      hint: "Empty uses the project's name",
      path: 'remoteControl.prefix',
      check: (text) => (PREFIX.test(text) ? null : PREFIX_PROBLEM),
      draft,
    }),
    savedSelectRow({
      title: 'Keep attachments',
      hint: 'How long files you send stay on this computer',
      path: 'attachments.keepDays',
      choices: KEEP,
      saved: (settings) => settings?.attachments?.keepDays,
      nameOf: days,
      draft,
      store,
    }),
  ]);
}

export const integrations = Object.freeze({ render });
