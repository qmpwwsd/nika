// Where a floating box goes beside its button: numbers in, numbers out, no DOM.

/** To the right of `button`, centred on it; to the left when the right has no room. */
function besideOf({ button, box, gap, left, right, top, bottom }) {
  const roomRight = right - button.right - gap;
  const roomLeft = button.left - gap - left;
  const toLeft = box.width > roomRight && roomLeft > roomRight;
  const maxWidth = Math.max(0, toLeft ? roomLeft : roomRight);
  const x = toLeft ? button.left - gap - Math.min(box.width, maxWidth) : button.right + gap;
  const height = Math.min(box.height, bottom - top);
  const centred = (button.top + button.bottom - height) / 2;
  const y = Math.min(Math.max(centred, top), bottom - height);
  return { x, y, maxWidth, maxHeight: bottom - top, up: false };
}

/**
 * `{ x, y, maxWidth, maxHeight, up }` of a box beside `button` inside `space`, or null when something cannot be
 * measured. Right edges line up, else left edges, else the box is shifted inside. It goes below the button, or above
 * when it does not fit below and there is more room above; its height is cut to that room. `side: 'right'` puts it at
 * the side instead.
 */
export function place({ button, box, space, gap = 6, margin = 8, side }) {
  const left = space.left + margin;
  const right = space.right - margin;
  const top = space.top + margin;
  const bottom = space.bottom - margin;
  const numbers = [button.left, button.right, button.top, button.bottom, box.width, box.height];
  if (![...numbers, left, right, top, bottom].every(Number.isFinite)) return null;
  if (box.width <= 0 || box.height <= 0 || right <= left || bottom <= top) return null;
  if (side === 'right') return besideOf({ button, box, gap, left, right, top, bottom });
  const maxWidth = right - left;
  const width = Math.min(box.width, maxWidth);
  const fits = (x) => x >= left && x + width <= right;
  let x = button.right - width;
  if (!fits(x)) x = fits(button.left) ? button.left : Math.min(Math.max(x, left), right - width);
  const below = button.bottom + gap;
  const roomBelow = bottom - below;
  const roomAbove = button.top - gap - top;
  const up = box.height > roomBelow && roomAbove > roomBelow;
  const maxHeight = Math.max(0, up ? roomAbove : roomBelow);
  const y = up ? button.top - gap - Math.min(box.height, maxHeight) : below;
  return { x, y, maxWidth, maxHeight, up };
}
