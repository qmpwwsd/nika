// The rows of Settings: words on the left, a control on the right. A row with a path shows the value of the one draft,
// writes into it and follows it. Every row is `{ el, path, focus(), stop() }`.
import { describe, field, h, icon, safeText, segmented, select, stepper, toggle } from '../../shared/index.js';

const NEEDS = 'Needs a newer nika host.';
let rows = 0;

/** Puts the ids that describe `target` in one order: the hint, what the control adds (the reason), the problem. */
function order(target, hintId, problemId) {
  const rank = (id) => (id === hintId ? 0 : id === problemId ? 2 : 1);
  const now = target.getAttribute('aria-describedby') ?? '';
  const next = now
    .split(' ')
    .sort((a, b) => rank(a) - rank(b))
    .join(' ');
  if (next !== now) target.setAttribute('aria-describedby', next);
}

function markInvalid(target, problemId, on) {
  if (on) target.setAttribute('aria-invalid', 'true');
  else target.removeAttribute('aria-invalid');
  describe(target, problemId, on);
}

/**
 * One row. `control` is a node of its own, a control `{ el, target, set?, setOff? }` that the title already names, or
 * nothing. `hint`, `why` and `error` are words, or a function of the draft; with a `path` the row needs the `draft`.
 */
export function row({ title, hint = null, control = null, path = null, draft = null, why = null, error = null }) {
  rows += 1;
  const hintId = `nika-hint-${rows}`;
  const problemId = `nika-problem-${rows}`;
  const made = control instanceof Node ? { el: control } : control;
  const target = made?.target ?? null;
  // The control's name is the title, so a screen reader does not read the visible one too.
  const titleLine = h('span', { class: 'set-title', 'aria-hidden': target ? 'true' : null }, title);
  const hintLine = h('span', { class: 'set-hint', id: hintId });
  const problemLine = h('span', { class: 'set-problem', id: problemId });
  const words = h('div', { class: 'set-words' }, titleLine, hintLine);
  const el = h('div', { class: 'set-row' }, words, made && h('div', { class: 'set-control' }, made.el));
  const resolve = (value) => (typeof value === 'function' ? value(draft) : value);
  let reason = null;

  function showHint() {
    const text = resolve(hint);
    hintLine.textContent = text ? safeText(text, 500) : '';
    hintLine.hidden = !text;
    if (target) describe(target, hintId, Boolean(text));
  }

  function showReason() {
    const lacking = path !== null && !draft.known(path);
    const next = lacking ? NEEDS : (resolve(why) ?? null);
    // Set only when the words change: setting again would rebuild the words the control shows.
    if (next !== reason) made?.setOff?.(next);
    reason = next;
  }

  function showProblem() {
    const text = (path === null ? null : draft.problemOf(path)) ?? resolve(error) ?? null;
    el.className = text ? 'set-row set-bad' : 'set-row';
    if (text) {
      problemLine.replaceChildren(icon('alert'), h('span', null, safeText(text, 500)));
      words.append(problemLine);
    } else problemLine.remove();
    if (target) markInvalid(target, problemId, Boolean(text));
  }

  function render() {
    showHint();
    showReason();
    if (path !== null) made?.set?.(draft.get(path));
    showProblem();
    if (target) order(target, hintId, problemId);
  }

  render();
  const unsubscribe = draft?.subscribe(render) ?? null;
  return {
    el,
    path,
    focus() {
      // A segmented control is a group: its chosen choice is the tab stop.
      (target?.querySelector('[tabindex="0"]') ?? target)?.focus();
    },
    stop: () => unsubscribe?.(),
  };
}

const hidden = (el) => {
  el.className = `${el.className} visually-hidden`;
};

export function segmentedRow({ title, path, options, draft, ...rest }) {
  const control = segmented({ label: title, options, value: draft.get(path), onChange: (v) => draft.set(path, v) });
  return row({ title, path, draft, control, ...rest });
}

export function selectRow({ title, path, options, draft, ...rest }) {
  const control = select({ label: title, options, value: draft.get(path), onChange: (v) => draft.set(path, v) });
  return row({ title, path, draft, control, ...rest });
}

export function toggleRow({ title, path, draft, ...rest }) {
  const control = toggle({ label: title, on: draft.get(path) === true, onChange: (on) => draft.set(path, on) });
  hidden(control.el.querySelector('.switch-label'));
  return row({ title, path, draft, control, ...rest });
}

export function stepperRow({ title, path, min, max, step, unit, draft, ...rest }) {
  const onChange = (v) => draft.set(path, v);
  const control = stepper({ label: title, value: draft.get(path), min, max, step, unit, onChange });
  return row({ title, path, draft, control, ...rest });
}

/** `check(text)` gives the words of what is wrong with a text, or null; they become the problem of the path. */
export function textRow({ title, path, maxLength, check = null, draft, ...rest }) {
  const onInput = (text) => draft.set(path, text, check?.(text) ?? null);
  const made = field({ label: title, maxLength, onInput });
  hidden(made.el.querySelector('label'));
  // A value that is no text is shown as none.
  const set = (value) => made.set(typeof value === 'string' ? value : '');
  return row({ title, path, draft, control: { ...made, set }, ...rest });
}
