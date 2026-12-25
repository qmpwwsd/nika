// The sheets behind the answers: the seen refusal, the top bar on a narrow window, and code nothing uses.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import * as shared from '../src/shared/index.js';
import { parseSheet } from './contrast.js';

const rules = (name) => parseSheet(fs.readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8')).rules;

/** The declarations of `selector` outside any at-rule; a later one wins. */
const declared = (name, selector) =>
  Object.fromEntries(
    rules(name)
      .filter((rule) => rule.at.length === 0 && rule.selector.split(/,\s*/).includes(selector))
      .flatMap((rule) => rule.decls),
  );

test('(+) a seen refusal is a line over the page; in a dialog it is a line of the dialog', () => {
  assert.equal(declared('app/frame.css', '#app > #say').position, 'absolute');
  assert.equal(declared('app/frame.css', '.said-seen').position, 'fixed');
  assert.equal(declared('app/frame.css', '.dialog-say > .said-seen').position, 'static');
});

test('(+) on a narrow window the search shrinks before the bell takes a second line', () => {
  const search = declared('widgets/topbar/topbar.css', '.topbar-search');
  // A basis of 0: the bar breaks its line by the smallest width of the search, not by its full one.
  assert.equal(search.flex, '1 1 0');
  assert.equal(search['max-width'], '380px');
  assert.equal(search['min-width'], '6rem');
});

test('(−) what nothing in the page uses is gone', () => {
  for (const name of ['chev-right', 'chev-down', 'arrow-right']) assert.equal(Object.hasOwn(shared.ICONS, name), false);
  assert.deepEqual(declared('styles/base.css', '.sr-only'), {});
  assert.equal(shared.place, undefined);
});
