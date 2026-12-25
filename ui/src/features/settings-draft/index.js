// The one draft of the settings: what differs from the saved document, and what is wrong with it. A path is
// 'group.key' or one key. The draft never changes the document it was given.
import { notify } from '../../shared/store.js';

export { guardLeaving } from './leave.js';

const RESERVED = new Set(['__proto__', 'constructor', 'prototype']);

const isGroup = (value) => typeof value === 'object' && value !== null && !Array.isArray(value);

/** Whether `settings` has the key at `path`. A bare group, a missing key or a reserved name is not known. */
export function known(settings, path) {
  const parts = String(path).split('.');
  if (parts.length > 2 || parts.some((part) => part === '' || RESERVED.has(part))) return false;
  const [first, second] = parts;
  if (!isGroup(settings) || !Object.hasOwn(settings, first)) return false;
  if (second === undefined) return !isGroup(settings[first]);
  return isGroup(settings[first]) && Object.hasOwn(settings[first], second);
}

/** The value of a known `path` of `settings`. */
function read(settings, path) {
  const [first, second] = path.split('.');
  return second === undefined ? settings[first] : settings[first][second];
}

const differs = (saved, edits, path) => edits.has(path) && !Object.is(edits.get(path), read(saved, path));

function note(problems, path, words) {
  if (words) problems.set(path, words);
  else problems.delete(path);
}

/** The changed leaves of `edits` against `saved`, one level of groups; all of them without a document. */
function patchOf(saved, edits) {
  const patch = {};
  for (const [path, value] of edits) {
    if (saved !== null && !differs(saved, edits, path)) continue;
    const [first, second] = path.split('.');
    if (second === undefined) patch[first] = value;
    else patch[first] = { ...patch[first], [second]: value };
  }
  return patch;
}

/**
 * Over a newer document, drops an edit it holds already or has no key for, with the problem of its path. With `keep`
 * (a save is out) only the edits without a key go.
 */
function prune(saved, edits, problems, keep) {
  if (saved === null) return;
  for (const path of new Set([...edits.keys(), ...problems.keys()])) {
    if (known(saved, path) && (keep || !(edits.has(path) && !differs(saved, edits, path)))) continue;
    edits.delete(path);
    problems.delete(path);
  }
}

export function createDraft(settings = null) {
  let saved = settings;
  // The values that were set, and the words of what is wrong with a path.
  const edits = new Map();
  const problems = new Map();
  const subscribers = new Set();
  const answers = new Set();
  // A save is out, for the whole window. A value equal to the saved one stays then: the answer may change the document.
  let holding = false;
  const tell = (cause) => notify(subscribers, cause);
  const has = (path) => known(saved, path);
  const state = (path) => [edits.has(path), edits.get(path), problems.get(path)];
  const all = () => JSON.stringify([saved, [...edits], [...problems]]);

  /** Runs `apply` on `path` and tells the subscribers when it changed something. */
  function change(path, apply) {
    if (!has(path)) return;
    const before = state(path);
    apply(); // then an edit that equals the saved value goes, unless something is wrong with it
    if (!holding) settle(path);
    if (state(path).some((value, i) => !Object.is(value, before[i]))) tell();
  }

  /** Drops the edit of `path` when it equals the document and nothing is wrong with it. */
  function settle(path) {
    if (edits.has(path) && !problems.has(path) && !differs(saved, edits, path)) edits.delete(path);
  }

  /**
   * Says that a save is out: until the returned function is called, `set` keeps every value; then the equal ones go.
   * The subscribers hear of both.
   */
  function hold() {
    holding = true;
    tell();
    return () => {
      holding = false;
      for (const path of [...edits.keys()]) settle(path);
      tell();
    };
  }

  return {
    hold,
    saving: () => holding,
    /** Says how the save that was out ended, after the bar has said it: null, or `{ words, maybeSaved }`. */
    answered: (failure) => notify(answers, failure),
    onAnswer(fn) {
      answers.add(fn);
      return () => answers.delete(fn);
    },
    get(path) {
      if (saved === null) return undefined;
      return edits.has(path) ? edits.get(path) : has(path) ? read(saved, path) : undefined;
    },
    set(path, value, problem = null) {
      change(path, () => {
        edits.set(path, value);
        note(problems, path, problem);
      });
    },
    setProblem(path, words) {
      change(path, () => note(problems, path, words));
    },
    problemOf: (path) => problems.get(path) ?? null,
    problems: () => [...problems.keys()],
    /** The paths that differ or have a problem. */
    changed: () => [...new Set([...edits.keys(), ...problems.keys()])],
    /** The changed leaves, one level of groups. */
    patch: () => patchOf(saved, edits),
    /** Takes a newer document: edits stay, but not one that is saved now or whose key is gone. */
    rebase(next) {
      const before = all();
      saved = next;
      prune(saved, edits, problems, holding);
      // Not the user's own doing, and the subscribers are told so.
      if (all() !== before) tell('rebase');
    },
    discard() {
      if (edits.size === 0 && problems.size === 0) return;
      edits.clear();
      problems.clear();
      tell();
    },
    known: has,
    subscribe(fn) {
      subscribers.add(fn);
      return () => subscribers.delete(fn);
    },
  };
}
