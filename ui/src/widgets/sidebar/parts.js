// What the parts of the sidebar share: drawing only what changed, the words of a count, and saying a refusal.
import { BUSY_WORDS, UNREAD_WORDS, unanswered, unread } from '../../shared/index.js';

const FAILED = 'That did not work. Try again.';
const UNANSWERED = 'No answer yet. It is not known whether that worked.';

/** A `draw(view)` that calls `fn` only when `view` is not the one drawn last. */
export function onChange(fn) {
  let drawn;
  return (view) => {
    const key = JSON.stringify(view);
    if (key === drawn) return;
    drawn = key;
    fn(view);
  };
}

export const needs = (n) => `${n} need${n === 1 ? 's' : ''} you`;

/** In the rail the words of `el` are not seen, so its name is its tooltip, at the side. */
export function nameTip(el, name, rail) {
  if (rail) {
    el.setAttribute('data-tip', name);
    el.setAttribute('data-tip-side', 'right');
  } else {
    el.removeAttribute('data-tip');
    el.removeAttribute('data-tip-side');
  }
}

const UNREACHABLE = 'The host is not reachable. Try again.';
// The reasons with which the shell says that it did not reach the host.
const LINK_REASONS = ['no-program', 'not-running', 'not-nika', 'setup', 'connecting'];
// A call that a closing host cut may have added the folder; the list is read again when the host is back.
const CUT = 'No answer yet, so nika does not know whether the folder was added. Look in the list before you try again.';

/** The words of a refused folder that the code alone decides. */
const BY_CODE = new Map([
  ['not_found', 'That folder is not there.'],
  ['invalid', 'nika cannot use that folder. Choose another one.'],
]);

/** The words that the code and the reason decide together. */
const BY_REASON = new Map([
  ['conflict limit', 'The project list is full. Remove a project first.'],
  ['conflict config-full', "nika's settings file is full. The folder was not added."],
  ['conflict dialog-open', 'A folder window is already open.'],
  ['unavailable busy', BUSY_WORDS],
  ['unavailable closed', CUT],
  ['unavailable timeout', 'No answer yet. Look in the list before you try again.'],
  ['unavailable ', 'nika cannot change its settings file. Check it in Settings.'],
  ...LINK_REASONS.map((reason) => [`unavailable ${reason}`, UNREACHABLE]),
]);

/**
 * What "Add a project" does, here and in the page state: the shell's folder picker, which adds what was picked. The
 * answer is said through `say`; a closed picker says nothing. A refusal without words of its own is left to `attempt`.
 */
export function addProject({ bridge, say }) {
  return bridge.pickFolder().then(
    (answer) => {
      if (answer)
        say(answer.added ? `Added ${answer.project.name}.` : `${answer.project.name} is already in the list.`);
    },
    (error) => {
      const words = BY_CODE.get(error?.code) ?? BY_REASON.get(`${error?.code} ${error?.reason ?? ''}`);
      if (!words) throw error;
      say(words, { seen: true });
    },
  );
}

/** Runs `run`, an action the user asked for, and says so through `say` when it is refused. */
export function attempt(say, run) {
  say('');
  // A refused press is seen, not only spoken.
  const words = (error) => (unread(error) ? UNREAD_WORDS : unanswered(error) ? UNANSWERED : FAILED);
  return new Promise((resolve) => resolve(run())).catch((error) => say(words(error), { seen: true }));
}
