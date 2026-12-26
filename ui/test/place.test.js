// Where a floating box goes: numbers in, numbers out.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { place } from '../src/shared/ui/place.js';

const space = { left: 0, right: 800, top: 0, bottom: 600 };
const at = (left, right, top = 100, bottom = 130) => ({ left, right, top, bottom });
const put = (button, box = { width: 200, height: 100 }, parts = {}) => place({ button, box, space, ...parts });

test('(+) placement: right, left, shifted, narrowed, up', () => {
  assert.deepEqual(put(at(660, 700)), { x: 500, y: 136, maxWidth: 784, maxHeight: 456, up: false });
  assert.equal(put(at(20, 60)).x, 20);
  const narrow = { left: 0, right: 300, top: 0, bottom: 600 };
  const shifted = place({ button: at(100, 140), box: { width: 280, height: 100 }, space: narrow });
  assert.equal(shifted.x, 8);
  const tight = { left: 0, right: 280, top: 0, bottom: 600 };
  const cut = place({ button: at(100, 140), box: { width: 300, height: 100 }, space: tight });
  assert.deepEqual([cut.x, cut.maxWidth], [8, 264]);
  const up = put(at(660, 700, 500, 530), { width: 200, height: 100 });
  assert.deepEqual([up.up, up.y, up.maxHeight], [true, 394, 486]);
});

test('(+) the height is cut to what is left, below or above', () => {
  const below = put(at(660, 700), { width: 200, height: 900 });
  assert.deepEqual([below.up, below.y, below.maxHeight], [false, 136, 456]);
  const above = put(at(660, 700, 400, 430), { width: 200, height: 900 });
  assert.deepEqual([above.up, above.y, above.maxHeight], [true, 8, 386]);
});

test('(+) another gap and margin are used', () => {
  const spot = put(at(660, 700), undefined, { gap: 0, margin: 0 });
  assert.deepEqual([spot.y, spot.maxWidth], [130, 800]);
});

test('(−) the margin is exact: 8 fits, 7 does not', () => {
  assert.equal(put(at(178, 208)).x, 8);
  assert.equal(put(at(177, 207)).x, 177);
  assert.equal(put(at(100, 130, 456, 486), { width: 200, height: 100 }).up, false);
  assert.equal(put(at(100, 130, 457, 487), { width: 200, height: 100 }).up, true);
});

const beside = (button, parts = {}) =>
  place({ button, box: { width: 200, height: 30 }, space, gap: 0, side: 'right', ...parts });

test('(+) a side box goes to the right, vertically centred on the button', () => {
  const spot = beside(at(12, 52, 100, 136));
  assert.deepEqual(spot, { x: 52, y: 103, maxWidth: 740, maxHeight: 584, up: false });
  assert.equal(beside(at(12, 52), { gap: 6 }).x, 58);
});

test('(+) a side box goes left when the right has no room', () => {
  const spot = beside(at(740, 780));
  assert.deepEqual([spot.x, spot.maxWidth], [540, 732]);
});

test('(+) a side box is shifted inside at the top and at the bottom edge', () => {
  assert.equal(beside(at(12, 52, 0, 10)).y, 8);
  assert.equal(beside(at(12, 52, 590, 600)).y, 562);
});

test('(−) with room on neither side it takes the larger one and is narrowed', () => {
  const narrow = { left: 0, right: 200, top: 0, bottom: 600 };
  const right = beside(at(60, 100), { space: narrow });
  assert.deepEqual([right.x, right.maxWidth], [100, 92]);
  const left = beside(at(100, 140), { space: narrow });
  assert.deepEqual([left.x, left.maxWidth], [8, 92]);
});

test('(−) nothing measurable places nothing', () => {
  assert.equal(put(at(10, 40), { width: 0, height: 0 }), null);
  assert.equal(put(at(10, 40), { width: 200, height: Number.NaN }), null);
  const none = { left: 0, right: undefined, top: 0, bottom: undefined };
  assert.equal(place({ button: at(10, 40), box: { width: 1, height: 1 }, space: none }), null);
  const closed = { left: 0, right: 10, top: 0, bottom: 10 };
  assert.equal(place({ button: at(1, 2), box: { width: 1, height: 1 }, space: closed }), null);
});
