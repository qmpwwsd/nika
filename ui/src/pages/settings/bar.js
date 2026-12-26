// The save bar of Settings: how much differs, Discard and Save, and what a save said. It stays in the page; its parts
// are hidden and shown, so the focus it holds is not lost by a redraw.
import {
  BUSY_WORDS,
  button,
  disable,
  HostError,
  h,
  icon,
  safeText,
  UNREAD_WORDS,
  unanswered,
  unread,
} from '../../shared/index.js';
import { pageOf } from './sections.js';

const SAVED_MS = 4000;
const SAVING = 'Saving…';
const OFFLINE = "nika's host is not connected.";
const FULL = 'config.json is full. Remove something first.';
const UNWRITTEN = 'nika could not write config.json.';
const KEPT = 'Your changes are still here.';
const UNKNOWN = 'No answer yet, so it is not known whether your changes were saved.';
const UNREACHABLE = "nika's host is not reachable.";
// The reasons with which the shell says that the save did not reach the host.
const NO_ROAD = ['no-program', 'not-running', 'not-nika', 'setup'];
const NOT_REACHED = [...NO_ROAD, 'no-host', 'connecting'];

/** The words of why `error` refused a save; `kept` says whether the draft still holds changes. */
function wordsOf(error, kept) {
  const code = error instanceof HostError ? error.code : 'internal';
  const keeping = (words) => [kept ? `${words} ${KEPT}` : words];
  if (code === 'conflict' && error.reason === 'config-full') return [FULL];
  if (unanswered(error)) return [UNKNOWN];
  if (unread(error)) return [UNREAD_WORDS];
  if (code === 'unavailable') {
    if (error.reason === 'busy') return keeping(BUSY_WORDS);
    if (NOT_REACHED.includes(error.reason)) return keeping(NO_ROAD.includes(error.reason) ? UNREACHABLE : OFFLINE);
    // With no reason it is the host's own answer: it could not write.
    if (!error.reason) return keeping(UNWRITTEN);
  }
  return ['Could not save (', h('code', { text: code }), ').'];
}

/** A save that did not end well, for the leave question; `maybeSaved` when there is nothing it can discard. */
const failureOf = (error, draft) => ({
  words: wordsOf(error, draft.changed().length > 0),
  maybeSaved: unanswered(error) || unread(error),
});

/** The field and words of a refusal that names one, or null. */
function fieldOf(error) {
  if (!(error instanceof HostError) || error.code !== 'invalid') return null;
  const { field, why } = error.detail ?? {};
  if (typeof field !== 'string' || typeof why !== 'string') return null;
  const words = safeText(why, 200).trim();
  return words ? { field, words: words.charAt(0).toUpperCase() + words.slice(1) } : null;
}

/** The nodes of the bar. */
function viewOf({ onSave, onDiscard }) {
  const count = h('span', { class: 'set-bar-count' });
  const names = h('span', { class: 'set-bar-names' });
  const words = h('div', { class: 'set-bar-words' }, count, names);
  const save = button({ label: 'Save', kind: 'primary', onClick: onSave });
  const discard = button({ label: 'Discard', onClick: onDiscard });
  const actions = h('div', { class: 'set-bar-actions' }, discard, save);
  const saved = h('div', { class: 'set-bar-saved' }, icon('check'), h('span', { text: 'Saved' }));
  const el = h('div', { class: 'set-bar' }, words, saved, actions);
  return { el, count, names, words, save, actions, saved };
}

/** Whether `draft`'s state differs from what a refusal saw. */
const keyOf = (draft) => JSON.stringify([draft.patch(), draft.problems()]);

/** What a save said: the word Saved for a while, or why it was refused, until the next edit. */
function createOutcome({ view, draft, say, win, redraw }) {
  let saved = false;
  let failure = null;
  let timer = null;

  function endSaved() {
    saved = false;
    if (timer !== null) win.clearTimeout(timer);
    timer = null;
  }

  function fail(node, unsure = false) {
    failure?.node.remove();
    failure = node && { node, unsure, key: keyOf(draft) };
    if (failure) view.el.append(failure.node);
  }

  return {
    saved: () => saved,
    failed: () => failure !== null,
    endSaved,
    fail,
    succeed() {
      saved = true;
      say('Saved');
      timer = win.setTimeout(() => {
        endSaved();
        redraw();
      }, SAVED_MS);
    },
    /**
     * An edit of the user ends the word Saved and, when it changes what a refusal saw, the refusal. A newer document
     * leaves the word, and also a doubt whether a save was made: reading again is what follows that doubt.
     */
    edited(byUser) {
      if (byUser) endSaved();
      if (failure && failure.key !== keyOf(draft) && (byUser || !failure.unsure)) fail(null);
    },
  };
}

/** Save is off with its reason; the button changes only when the reason does. */
function reasonOf(save) {
  let reason = null;
  let undo = null;
  return (next) => {
    if (next === reason) return;
    undo?.();
    undo = next ? disable(save, { label: 'Save', why: next }) : null;
    reason = next;
  };
}

/** Shows what differs and what was said; returns whether there is anything to save. */
function paint(view, { draft, sections, outcome }) {
  const paths = draft.changed();
  const open = draft.saving() || paths.length > 0;
  view.el.hidden = !(open || outcome.saved() || outcome.failed());
  view.words.hidden = !open;
  view.actions.hidden = !open;
  view.saved.hidden = !outcome.saved();
  // While a save is out there may be nothing left to count: no number then.
  view.count.hidden = paths.length === 0;
  view.count.textContent = view.count.hidden ? '' : `${paths.length} unsaved change${paths.length === 1 ? '' : 's'}`;
  const dirty = sections.filter((section) => section.paths.some((path) => paths.includes(path)));
  view.names.textContent = dirty.map((section) => section.title).join(', ');
  return open;
}

/** The value `patch` holds for `path`, or undefined when it holds none. */
function sentOf(patch, path) {
  const [first, second] = path.split('.');
  return second === undefined ? patch[first] : patch[first]?.[second];
}

/**
 * Puts the words of `error` on the row it names, or in the bar. A row is marked only while it still holds the value of
 * `patch`, which is what the host judged.
 */
function refuse(error, patch, { draft, sections, hasRow, reveal, outcome }) {
  const found = fieldOf(error);
  const judged = found && Object.is(draft.get(found.field), sentOf(patch, found.field));
  if (judged && pageOf(found.field, sections) && draft.known(found.field) && hasRow(found.field)) {
    draft.setProblem(found.field, found.words);
    // Behind a dialog no row is shown and no focus moves: the bar says the refusal until the dialog goes.
    if (!document.body.querySelector('dialog')) return reveal(found.field);
  }
  outcome.fail(
    h(
      'p',
      { class: 'set-alert', role: 'alert' },
      icon('alert'),
      h('span', null, wordsOf(error, draft.changed().length > 0)),
    ),
    unanswered(error),
  );
}

/** What a press of Save sends, or null: a draft with a problem opens the row of the first one instead. */
function patchToSend({ draft, store, reveal }) {
  if (!store.get().settings) return null;
  const [first] = draft.problems();
  if (first !== undefined) {
    reveal(first);
    return null;
  }
  return draft.changed().length === 0 ? null : draft.patch();
}

/** What `task` rejected with, or null. */
const errorOf = (task) =>
  task().then(
    () => null,
    (error) => error,
  );

/**
 * `{ el, stop() }`. `sections` name the pages of the paths, `reveal(path)` shows the row of a path, `hasRow(path)`
 * says whether one is drawn, and `focusHome()` takes the focus the bar held when its buttons go.
 */
export function createSaveBar({ draft, store, save, say, win, sections, reveal, hasRow, focusHome }) {
  let stopped = false;
  const view = viewOf({ onSave: () => press(), onDiscard: () => dismiss() });
  const outcome = createOutcome({ view, draft, say, win, redraw: () => draw() });
  const setReason = reasonOf(view.save);

  function draw() {
    if (stopped) return;
    const held = view.el.contains(document.activeElement);
    const open = paint(view, { draft, sections, outcome });
    setReason(draft.saving() ? SAVING : store.get().link.state === 'online' ? null : OFFLINE);
    if (held && !open) focusHome();
  }

  async function press() {
    const patch = draft.saving() ? null : patchToSend({ draft, store, reveal });
    if (!patch) return;
    outcome.endSaved();
    outcome.fail(null);
    say('');
    // The subscribers hear of it, so the bar draws itself as busy.
    const release = draft.hold();
    const error = await errorOf(() => save(patch));
    release();
    if (!stopped) {
      if (error) refuse(error, patch, { draft, sections, hasRow, reveal, outcome });
      else outcome.succeed();
      draw();
    }
    // What the leave question asks next.
    draft.answered(error && failureOf(error, draft));
  }

  function dismiss() {
    outcome.fail(null);
    draft.discard();
    draw();
  }

  const unsubscribe = draft.subscribe((cause) => {
    if (!draft.saving()) outcome.edited(cause !== 'rebase');
    draw();
  });
  const off = store.subscribe((state, prev) => {
    if (state.link !== prev.link) draw();
  });
  draw();
  return {
    el: view.el,
    stop() {
      stopped = true;
      outcome.endSaved();
      unsubscribe();
      off();
    },
  };
}
