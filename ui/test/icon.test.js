// The icon set: one path per name inside the 24 grid, and the kind icons the kernel knows.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, test } from 'node:test';
import { ICONS, icon, KIND_ICONS } from '../src/shared/index.js';
import { installDom } from './fake-dom.js';

const SVG = 'http://www.w3.org/2000/svg';
const SIZES = [14, 16, 20, 24];

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());

/** Each `M x y` of a path `d`; lower-case `m` is relative and left out. */
const absoluteMoves = (d) =>
  [...d.matchAll(/M\s*(-?[\d.]+)[\s,]*(-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])]);

test('(+) every icon is one path inside the 24 grid', () => {
  assert.ok(Object.keys(ICONS).length > 30);
  assert.ok(Object.isFrozen(ICONS));
  for (const [name, d] of Object.entries(ICONS)) {
    assert.match(d, /^M[MLHVACSQZ\d\s.,-]*$/i, name);
    const moves = absoluteMoves(d);
    assert.ok(moves.length > 0, name);
    for (const value of moves.flat()) assert.ok(value >= 0 && value <= 24, `${name}: ${value}`);
  }
});

test('(+) an icon is a hidden svg with one path, at every size', () => {
  for (const size of SIZES) {
    const svg = icon('check', { size });
    assert.equal(svg.namespaceURI, SVG);
    assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
    assert.equal(svg.getAttribute('aria-hidden'), 'true');
    assert.equal(svg.getAttribute('class'), `icon icon-${size}`);
    assert.equal(svg.children.length, 1);
    assert.equal(svg.children[0].tag, 'path');
    assert.equal(svg.children[0].namespaceURI, SVG);
    assert.equal(svg.children[0].getAttribute('d'), ICONS.check);
  }
  assert.equal(icon('check').getAttribute('class'), 'icon icon-16');
});

test('(−) an unknown icon throws', () => {
  for (const name of ['nope', 'constructor', '__proto__', '', undefined]) {
    assert.throws(() => icon(name), /icon/, String(name));
  }
  for (const size of [0, 12, 18, '16', null]) assert.throws(() => icon('check', { size }), /size/, String(size));
});

test('(+) the kind icons are the 16 of the kernel', () => {
  const source = fs.readFileSync(new URL('../../crates/nika-kernel/src/ids/choices.rs', import.meta.url), 'utf8');
  const block = source.slice(source.indexOf('KindIcon, "kind icon"'), source.indexOf('#[cfg(test)]'));
  const kernel = [...block.matchAll(/=> "([a-z-]+)",/g)].map((m) => m[1]);
  assert.equal(kernel.length, 16);
  assert.deepEqual(KIND_ICONS, kernel);
  assert.ok(Object.isFrozen(KIND_ICONS));
  for (const name of KIND_ICONS) assert.ok(Object.hasOwn(ICONS, name), name);
});
