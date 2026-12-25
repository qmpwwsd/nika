// What the bell needs of a popover: placing it again, hearing of its close, and the sheet that sizes it.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { after, before, beforeEach, test } from 'node:test';
import { button, createPopover, h } from '../src/shared/index.js';
import { parseSheet } from './contrast.js';
import { focus, installDom } from './fake-dom.js';
import { fakeWindow } from './fake-window.js';

let restore;
before(() => {
  restore = installDom();
});
after(() => restore());
beforeEach(() => {
  focus.el = null;
  document.body.replaceChildren();
});

const popup = () => document.body.querySelector('.popover');

/** A popover over a button that stands at the top. */
function popover(more = {}) {
  const opener = button({ label: 'Open' });
  opener.rect = { x: 10, y: 10, width: 40, height: 30 };
  document.body.append(opener);
  const render = () => h('p', null, 'x');
  return createPopover({ doc: document, win: fakeWindow(), button: opener, label: 'Box', render, ...more });
}

test('(+) a popover is placed again, measured without its old limits', () => {
  const one = popover();
  one.open();
  const box = popup();
  box.style.setProperty('max-height', '50px');
  box.style.setProperty('max-width', '50px');
  let measured;
  box.getBoundingClientRect = () => {
    measured = { ...box.style.props };
    return { width: 100, height: 200, top: 0, left: 0, right: 100, bottom: 200 };
  };
  one.place();
  assert.equal(measured['max-height'], undefined);
  assert.equal(measured['max-width'], '1008px', 'that of the window, not the old one');
  assert.equal(box.style.props['max-height'], '714px');
  assert.equal(box.style.props.top, '46px');
  one.destroy();
});

test('(−) a closed popover places nothing, and each close is told once', () => {
  let closes = 0;
  const one = popover({ onClose: () => closes++ });
  one.place();
  one.close();
  assert.equal(closes, 0);
  one.open();
  one.close();
  one.close();
  assert.equal(closes, 1);
  one.destroy();
  assert.equal(popup(), null);
});

test('(+) the bell is 420 px inside the window, and only its list scrolls', () => {
  const css = fs.readFileSync(new URL('../src/widgets/bell/bell.css', import.meta.url), 'utf8');
  const { rules } = parseSheet(css);
  const declsOf = (name) =>
    Object.fromEntries(
      rules.filter((rule) => rule.selector.split(/\s*,\s*/).includes(name)).flatMap((rule) => rule.decls),
    );
  assert.match(declsOf('.bell').width, /420px/);
  // Of the popover box, not of the window: the box's own scrollbar takes room from inside it.
  assert.equal(declsOf('.bell')['max-width'], '100%');
  assert.equal(declsOf('.bell-panel').overflow, 'auto');
  for (const name of ['.bell-name', '.bell-project', '.bell-text']) {
    assert.equal(declsOf(name)['text-overflow'], 'ellipsis', name);
  }
});
