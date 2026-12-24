// The rows of Settings: words on the left, a control on the right. A row with a path shows the value of the one draft,
// writes into it and follows it. Every row is `{ el, path, focus(), redraw(), stop() }`.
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
 * Puts the problem `text`, or none, under the row's words and marks the element that holds it: `made.input()`, or the
 * control's target.
 */
function problemLineOf({ el, words, made, problemId }) {
  const line = h('span', { class: 'set-problem', id: problemId });
  const target = made?.target ?? null;
  // The element that holds the mark: it can leave the page before the problem ends.
  let marked = null;
  return (text) => {
    el.className = text ? 'set-row set-bad' : 'set-row';
    if (text) {
      line.replaceChildren(icon('alert'), h('span', null, safeText(text, 500)));
      words.append(line);
    } else line.remove();
    if (!target) return;
    const bad = made.input?.() ?? target;
    if (marked && marked !== bad) markInvalid(marked, problemId, false);
    markInvalid(bad, problemId, Boolean(text));
    marked = bad;
  };
}

/** The rows of one section under one element: what a section's `render` gives. */
export function rowsOf(rows) {
  const el = h(
    'div',
    { class: 'set-rows' },
    rows.map((one) => one.el),
  );
  return { el, rows };
}

/** A function that gives a select the options of its argument, only when they differ, so an open list is left alone. */
export function optionKeeper(pick) {
  let shown = '';
  return (options) => {
    const key = JSON.stringify(options);
    if (key === shown) return;
    shown = key;
    pick.setOptions(options);
  };
}

/**
 * One row. `control` is a node of its own, a control `{ el, target, set?, setOff?, input? }` that the title already
 * names, or nothing; `input()` gives the element that holds the problem and the focus when it is not the target.
 * `hint`, `why` and `error` are words, or a function of the draft; with a `path` the row needs the `draft`.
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
  const words = h('div', { class: 'set-words' }, titleLine, hintLine);
  const el = h('div', { class: 'set-row' }, words, made && h('div', { class: 'set-control' }, made.el));
  const markProblem = problemLineOf({ el, words, made, problemId });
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

  function render() {
    showHint();
    showReason();
    if (path !== null) made?.set?.(draft.get(path));
    markProblem((path === null ? null : draft.problemOf(path)) ?? resolve(error) ?? null);
    if (target) order(target, hintId, problemId);
  }

  render();
  const unsubscribe = draft?.subscribe(render) ?? null;
  return {
    el,
    path,
    focus() {
      // A segmented control is a group: its chosen choice is the tab stop.
      (made?.input?.() ?? target?.querySelector('[tabindex="0"]') ?? target)?.focus();
    },
    redraw: render,
    stop: () => unsubscribe?.(),
  };
}

/** `made` that also draws itself again when what `pick` reads from the store's state changes. */
export function followRow(made, store, pick) {
  let seen = pick(store.get());
  const off = store.subscribe((state) => {
    const now = pick(state);
    if (now.every((value, i) => Object.is(value, seen[i]))) return;
    seen = now;
    made.redraw();
  });
  return {
    ...made,
    stop() {
      off();
      made.stop();
    },
  };
}

const hidden = (el) => {
  el.className = `${el.className} visually-hidden`;
};

/** A switch named by the row's title, so its own label is not shown. */
export function switchOf({ title, ...rest }) {
  const control = toggle({ label: title, ...rest });
  hidden(control.el.querySelector('.switch-label'));
  return control;
}

export function segmentedRow({ title, path, options, draft, ...rest }) {
  const control = segmented({ label: title, options, value: draft.get(path), onChange: (v) => draft.set(path, v) });
  return row({ title, path, draft, control, ...rest });
}

export function selectRow({ title, path, options, draft, ...rest }) {
  const control = select({ label: title, options, value: draft.get(path), onChange: (v) => draft.set(path, v) });
  return row({ title, path, draft, control, ...rest });
}

/**
 * A select over `choices` of `{ value, label }`. The saved value, which `saved(settings)` picks, is kept when it is
 * none of them: an extra choice, named by `nameOf` and marked "(saved)".
 */
export function savedSelectRow({ title, path, choices, saved, nameOf, draft, store, ...rest }) {
  const onChange = (v) => draft.set(path, v);
  const pick = select({ label: title, options: choices, value: draft.get(path), onChange });
  const keep = optionKeeper(pick);
  const set = (value) => {
    const held = saved(store.get().settings);
    const extra = held !== undefined && !choices.some((choice) => Object.is(choice.value, held));
    keep(extra ? [{ value: held, label: `${nameOf(held)} (saved)` }, ...choices] : choices);
    pick.set(value);
  };
  const made = row({ title, path, draft, control: { ...pick, set }, ...rest });
  return followRow(made, store, (state) => [saved(state.settings)]);
}

export function toggleRow({ title, path, draft, ...rest }) {
  const control = switchOf({ title, on: draft.get(path) === true, onChange: (on) => draft.set(path, on) });
  return row({ title, path, draft, control, ...rest });
}

export function stepperRow({ title, path, min, max, step, unit, format, draft, ...rest }) {
  const onChange = (v) => draft.set(path, v);
  const control = stepper({ label: title, value: draft.get(path), min, max, step, unit, format, onChange });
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
