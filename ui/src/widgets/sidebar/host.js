// The line at the foot of the sidebar: whether the host can be reached.
import { h, safeText, setChildren } from '../../shared/index.js';
import { onChange } from './parts.js';

/** The words and the status colour of each link state. */
const LINKS = {
  online: ['Host running', 'working'],
  offline: ['Host not reachable', 'ended'],
  mismatch: ['Host is an older version', 'waiting'],
  connecting: ['Connecting…', 'waiting'],
};

/** The words of the link `state`, as the foot of the sidebar says them. */
export const linkWords = (state) => LINKS[state]?.[0] ?? '';

/** `{ el, draw({ state, version }) }`; `version` is null while the shell has not told it. */
export function createHostBox() {
  const el = h('div', { class: 'side-host' });
  const draw = onChange(({ state, version }) => {
    const [words, colour] = LINKS[state];
    const text = state === 'online' && version !== null ? `${words} · ${safeText(version, 40)}` : words;
    setChildren(
      el,
      h(
        'p',
        // The rail shows the dot alone.
        { class: 'side-host-line', title: text },
        h('span', { class: `side-dot side-dot-${colour}`, 'aria-hidden': 'true' }),
        h('span', { class: 'side-host-words', text }),
      ),
    );
  });
  return { el, draw };
}
