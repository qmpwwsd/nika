// Leaving Settings with unsaved changes asks first. It asks of the router, so every way of leaving is asked: a link,
// Back, a typed address, the palette, the bell and the shell.
import { button, openDialog, routeHref } from '../../shared/index.js';

const TITLE = 'Leave without saving?';
// A save that is out cannot be taken back, so there is nothing to discard.
const SAVING_TITLE = 'Leave while nika is saving?';
// Nothing to lose, or not known whether there is.
const PLAIN_TITLE = 'Leave Settings?';

/** Each kind of question: its title, and whether it offers to discard. */
const KINDS = {
  saving: { title: SAVING_TITLE, discards: false },
  changes: { title: TITLE, discards: true },
  refused: { title: TITLE, discards: true },
  unknown: { title: PLAIN_TITLE, discards: false },
  nothing: { title: PLAIN_TITLE, discards: false },
};

/** How long a destructive button that took the place of a plain one stays off: a click on its way misses it. */
const ARM_MS = 500;

/** Asks before the page leaves Settings while `draft` holds changes. It returns what ends the asking. */
export function guardLeaving({ doc, win, router, draft }) {
  let question = null;
  // Which of `KINDS` the open question is.
  let kind = null;
  let opener = null;
  let timer = null;
  // The last address that was asked for while the question is open.
  let target = null;
  let stop = null;

  const isOpen = () => Boolean(question?.el.isConnected);

  function close() {
    if (timer !== null) win.clearTimeout(timer);
    timer = null;
    question?.close();
  }

  function go() {
    close();
    // Without a guard the way is free; it is set again for the next time.
    stop();
    router.go(target);
    stop = router.guard(allow);
  }

  function discard() {
    draft.discard();
    go();
  }

  /** Opens the question of `next`, in the place of the one that is open; `words` say what a save did. */
  function show(next, words = null) {
    const replaces = isOpen();
    if (replaces) close();
    else opener = doc.activeElement;
    kind = next;
    const { title, discards } = KINDS[next];
    const stay = button({ label: 'Stay', onClick: close });
    const leave = discards
      ? button({ label: 'Discard and leave', kind: 'danger', onClick: discard })
      : button({ label: 'Leave', onClick: go });
    question = openDialog({ doc, title, body: words, actions: [stay, leave], opener });
    if (!discards || !replaces) return;
    leave.disabled = true;
    timer = win.setTimeout(() => {
      leave.disabled = false;
    }, ARM_MS);
  }

  /** The open question follows the draft. After a question about a save it is the save's answer that decides. */
  function follow() {
    if (!isOpen()) return;
    if (draft.saving()) {
      if (kind !== 'saving') show('saving');
      return;
    }
    const left = draft.changed().length > 0;
    if (kind === 'changes' && !left) show('nothing');
    else if (kind === 'unknown' && !left) show('nothing');
    else if (kind === 'refused' && !left) show('nothing');
    else if (kind === 'nothing' && left) show('changes');
  }

  /** The save that the question was asked during has ended. */
  function answered(failure) {
    if (!isOpen() || kind !== 'saving') return;
    const left = draft.changed().length > 0;
    // A refusal is said even when there is nothing left to discard.
    if (failure) show(failure.maybeSaved ? 'unknown' : left ? 'refused' : 'nothing', failure.words);
    else if (left) show('changes');
    else go();
  }

  function allow(next, prev) {
    if (prev?.page !== 'settings' || next.page === 'settings' || draft.changed().length === 0) return true;
    target = routeHref(next.page, next.id);
    if (!isOpen()) show(draft.saving() ? 'saving' : 'changes');
    return false;
  }

  stop = router.guard(allow);
  const unfollow = draft.subscribe(follow);
  const unanswer = draft.onAnswer(answered);
  return () => {
    unfollow();
    unanswer();
    close();
    stop();
  };
}
