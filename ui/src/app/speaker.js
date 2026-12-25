// What the page says. The answer of an action and the title of a lost link each have their own place in the live
// region, so neither replaces the other. A dialog leaves the rest of the page inert: its own region says it then.
import { h, topDialog } from '../shared/index.js';

/**
 * Speaks into `region`, or into the open dialog. `speak(text, { seen })` says the answer of an action, `seen` for a
 * refusal, which is shown too; `speak.state(text)` says a lost link. '' takes the words away.
 */
export function createSpeaker({ doc, region }) {
  const slots = new Map();
  // A new element each time: the same words said again are new to a screen reader.
  function put(kind, text, seen) {
    slots.get(kind)?.remove();
    if (!text) return;
    const slot = h('span', { class: seen ? 'said-seen' : 'visually-hidden', text });
    slots.set(kind, slot);
    (topDialog(doc)?.querySelector('.dialog-say') ?? region).append(slot);
  }
  const speak = (text, { seen = false } = {}) => put('action', text, seen);
  speak.state = (text) => put('state', text, false);
  return speak;
}
