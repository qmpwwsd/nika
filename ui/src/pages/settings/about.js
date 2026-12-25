// About: what the shell and the link say, the folders with Copy, and doctor. It holds no setting.
import { button, h, safeText } from '../../shared/index.js';
import { followRow, row, rowsOf } from '../../widgets/settings-rows/index.js';
import { linkWords } from '../../widgets/sidebar/index.js';

const UNKNOWN = 'Not known yet';
const COPIED = 'Copied';
const FAILED = 'Could not copy this.';
const COPIED_MS = 4000;
const DOCTOR_WHY = 'Comes in a later version.';

/** A Copy button for what `text()` gives, the words of how it went, and `stop()`. */
function copier(title, text) {
  const said = h('span', { class: 'set-said', role: 'status' });
  let timer = null;
  let stopped = false;

  async function write() {
    clearTimeout(timer);
    said.textContent = '';
    let words = COPIED;
    try {
      await navigator.clipboard.writeText(text());
    } catch {
      words = FAILED;
    }
    if (stopped) return;
    clearTimeout(timer);
    said.textContent = words;
    if (words !== COPIED) return;
    timer = setTimeout(() => {
      said.textContent = '';
    }, COPIED_MS);
  }

  const el = button({ label: 'Copy', size: 'sm', onClick: write });
  el.setAttribute('aria-label', `Copy ${title}`);
  return {
    el,
    said,
    stop() {
      stopped = true;
      clearTimeout(timer);
    },
  };
}

/** A row that shows what `read(state)` gives, with Copy when `copy`; without a value there is nothing to copy. */
function valueRow({ title, read, copy = false, store }) {
  const shown = h('span', { class: 'set-value' });
  // The copy is the text as the shell gave it; the row shows it cleaned.
  const copying = copy ? copier(title, () => read(store.get())) : null;
  const made = row({ title, control: h('div', { class: 'set-text' }, shown, copying?.el, copying?.said) });

  function draw() {
    const value = read(store.get());
    shown.textContent = value ? safeText(value, 500) : UNKNOWN;
    if (copying) copying.el.hidden = !value;
  }

  draw();
  const follow = {
    ...made,
    redraw: draw,
    stop() {
      copying?.stop();
      made.stop();
    },
  };
  return followRow(follow, store, (state) => [read(state)]);
}

function doctorRow() {
  const run = button({ label: 'Run doctor', disabled: true, why: DOCTOR_WHY });
  return row({ title: 'Run doctor', hint: 'Checks nika, Claude and your folders', control: run });
}

function render({ store }) {
  return rowsOf([
    valueRow({ title: 'Version', read: (state) => state.shell?.version, store }),
    valueRow({ title: 'Host', read: (state) => linkWords(state.link.state), store }),
    valueRow({ title: 'Settings folder', read: (state) => state.shell?.config_dir, copy: true, store }),
    valueRow({ title: 'State folder', read: (state) => state.shell?.state_dir, copy: true, store }),
    doctorRow(),
  ]);
}

export const about = Object.freeze({ render });
