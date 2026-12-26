// The palette's dialog: a field over a list box. The focus stays in the field; the mark says which option Enter runs.
import { h, icon, openDialog, safeText, setChildren } from '../../shared/index.js';
import { entries } from './entries.js';
import { moveActive, rank } from './rank.js';

const TITLE = 'Search or run a command';
const GROUPS = { page: 'Page', setting: 'Setting', action: 'Action', project: 'Project' };
const LIST = 'palette-list';

/** The parts of the dialog's body. */
function parts() {
  return {
    input: h('input', {
      class: 'field-input palette-input',
      type: 'text',
      role: 'combobox',
      autocomplete: 'off',
      spellcheck: 'false',
      'aria-label': TITLE,
      'aria-controls': LIST,
      'aria-autocomplete': 'list',
    }),
    // Never focused: the keys are read on the field. A press on the list, its scrollbar too, leaves the focus there.
    list: h('div', {
      class: 'palette-list',
      id: LIST,
      role: 'listbox',
      'aria-label': 'Results',
      tabindex: '-1',
      onmousedown: (event) => event.preventDefault(),
    }),
    note: h('p', { class: 'palette-note' }),
    // Inside the dialog: the page's own live region is not read while a modal dialog is open.
    status: h('div', { class: 'visually-hidden', role: 'status' }),
  };
}

function optionOf({ label, detail, icon: name, kind }, index, onClick) {
  const words = h(
    'span',
    { class: 'palette-words' },
    h('span', { class: 'palette-label' }, label),
    detail && h('span', { class: 'palette-detail' }, detail),
  );
  const attrs = {
    class: 'palette-option',
    id: `${LIST}-${index}`,
    role: 'option',
    title: detail ? `${label}, ${detail}` : label,
    onclick: onClick,
  };
  return h('div', attrs, icon(name), words, h('span', { class: 'palette-kind' }, GROUPS[kind]));
}

/** `{ said, note }` of a result of `total` entries for `query`, of which `shown` are listed. */
function wordsOf(query, shown, total) {
  if (total === 0) {
    const nothing = `Nothing matches “${safeText(query.trim())}”`;
    return { said: nothing, note: nothing };
  }
  const said = `${total} result${total === 1 ? '' : 's'}`;
  return { said, note: total > shown ? `Showing ${shown} of ${total}.` : '' };
}

/** The list over `all`: `filter(query)` draws it, `key(event)` moves the mark or runs it. `run(entry)` does that. */
function createList({ input, list, note, status }, all, run) {
  let shown = [];
  // Kept here: the children of an element are a collection without the methods of an array.
  let options = [];
  let marked = -1;
  function mark(index) {
    marked = index;
    for (const [i, one] of options.entries()) one.setAttribute('aria-selected', String(i === index));
    const option = options[index];
    if (!option) input.removeAttribute('aria-activedescendant');
    else {
      input.setAttribute('aria-activedescendant', option.getAttribute('id'));
      option.scrollIntoView({ block: 'nearest' });
    }
  }
  function filter(query) {
    const found = rank(all, query);
    shown = found.shown;
    options = shown.map((one, i) => optionOf(one, i, () => run(one)));
    setChildren(list, options);
    input.setAttribute('aria-expanded', String(shown.length > 0));
    const words = wordsOf(query, shown.length, found.total);
    note.textContent = words.note;
    note.hidden = words.note === '';
    mark(shown.length > 0 ? 0 : -1);
    return words.said;
  }
  function key(event) {
    // While an input method composes, its keys are its own. WebKit sends the Enter that confirms a composition with
    // `isComposing` false and the key code 229.
    if (event.isComposing || event.keyCode === 229) return;
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      mark(moveActive(marked, shown.length, event.key));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      // A held Enter, the one that opened the palette for one, runs nothing.
      if (!event.repeat && shown[marked]) run(shown[marked]);
    }
  }
  input.addEventListener('input', () => {
    status.textContent = filter(input.value);
  });
  input.addEventListener('keydown', key);
  return { filter };
}

/**
 * Opens the palette over what `store` holds now and gives `{ close() }`. `actions` are those of `entries` without
 * `go`, which is `router`'s. `shown` is as in `entries`. The focus goes back to `opener`.
 */
export function openPalette({ doc, store, router, actions, opener, shown }) {
  const { snapshot, settings, link } = store.get();
  const all = entries({
    snapshot,
    shown,
    // A theme can be saved only over the link, and only beside settings that were read.
    settings: link.state === 'online' ? settings : null,
    actions: { ...actions, go: (href) => router.go(href) },
  });
  const view = parts();
  let dialog = null;
  const run = (entry) => {
    // Closed first: the focus it gives back must not take it from what the entry opens.
    dialog.close();
    entry.run(opener);
  };
  const { filter } = createList(view, all, run);
  const body = [view.input, view.list, view.note, view.status];
  dialog = openDialog({ doc, title: TITLE, body, opener });
  dialog.el.className = 'dialog palette';
  // The body as a description would read the whole list out.
  dialog.el.removeAttribute('aria-describedby');
  filter('');
  return { close: dialog.close };
}
