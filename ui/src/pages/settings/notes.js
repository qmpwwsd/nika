// The warnings the host sent with the settings, each once, as text. The notes of a migration are in the banner that
// every page shows.
import { h, icon, safeText, setChildren } from '../../shared/index.js';

const KINDS = [['warnings', 'warning', 'alert', 'Warning']];

const note = ([, kind, name, word], text) =>
  h('p', { class: `set-note set-note-${kind}` }, icon(name), h('strong', { text: word }), ' ', h('span', { text }));

/** `{ el, draw(state) }`: the notes of the store's state; the element is empty without any. */
export function createNotes() {
  const el = h('div', { class: 'set-notes' });
  let shown = null;
  function draw(state) {
    const seen = new Set();
    const lines = KINDS.flatMap((kind) =>
      (state[kind[0]] ?? [])
        .map((raw) => safeText(raw, 500))
        .filter((text) => !seen.has(text) && seen.add(text))
        .map((text) => [kind, text]),
    );
    const key = JSON.stringify(lines.map(([kind, text]) => [kind[1], text]));
    if (key === shown) return;
    shown = key;
    el.hidden = lines.length === 0;
    setChildren(
      el,
      lines.map(([kind, text]) => note(kind, text)),
    );
  }
  return { el, draw };
}
