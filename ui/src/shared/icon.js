// An icon as SVG. `h` builds HTML only, so the two elements are made here; how they are drawn is in components.css.
import { ICONS } from './icons-data.js';

const SVG = 'http://www.w3.org/2000/svg';
const SIZES = [14, 16, 20, 24];

/** The icon `name`, hidden from a screen reader: the control around it carries the words. */
export function icon(name, { size = 16 } = {}) {
  if (!Object.hasOwn(ICONS, name)) throw new TypeError(`icon: ${name}`);
  if (!SIZES.includes(size)) throw new TypeError(`icon size: ${size}`);
  const svg = document.createElementNS(SVG, 'svg');
  // An SVG element has no writable className.
  svg.setAttribute('class', `icon icon-${size}`);
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', ICONS[name]);
  svg.append(path);
  return svg;
}
