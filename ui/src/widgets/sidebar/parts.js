// What the parts of the sidebar share: drawing only what changed, the words of a count, and saying a refusal.

const FAILED = 'That did not work. Try again.';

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

/** What "Add a project" does, here and in the page state: the shell's folder picker. */
export const addProject = ({ bridge }) => bridge.pickFolder();

/** Runs `run`, an action the user asked for, and says so through `say` when it is refused. */
export function attempt(say, run) {
  say('');
  return new Promise((resolve) => resolve(run())).catch(() => say(FAILED));
}
