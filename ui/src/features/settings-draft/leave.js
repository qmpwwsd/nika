// Leaving Settings with unsaved changes asks first. It asks of the router, so every way of leaving is asked: a link,
// Back, a typed address, the palette, the bell and the shell.
import { button, openDialog, routeHref } from '../../shared/index.js';

const TITLE = 'Leave without saving?';

/** Asks before the page leaves Settings while `draft` holds changes. It returns what ends the asking. */
export function guardLeaving({ doc, router, draft }) {
  let question = null;
  // The last address that was asked for while the question is open.
  let target = null;
  let stop = null;

  function leave() {
    question.close();
    draft.discard();
    // Without a guard the way is free; it is set again for the next time.
    stop();
    router.go(target);
    stop = router.guard(allow);
  }

  function ask() {
    const stay = button({ label: 'Stay', onClick: () => question.close() });
    const discard = button({ label: 'Discard and leave', kind: 'danger', onClick: leave });
    question = openDialog({ doc, title: TITLE, actions: [stay, discard], opener: doc.activeElement });
  }

  function allow(next, prev) {
    if (prev?.page !== 'settings' || next.page === 'settings' || draft.changed().length === 0) return true;
    target = routeHref(next.page, next.id);
    if (!question?.el.isConnected) ask();
    return false;
  }

  stop = router.guard(allow);
  return () => {
    question?.close();
    stop();
  };
}
