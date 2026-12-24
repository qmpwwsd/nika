// Two faults of the Settings layout: a list entry that wrapped with its mark, and row text that started to the right of
// its section heading.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { test } from 'node:test';
import { parseSheet } from './contrast.js';

const sheet = (name) => parseSheet(fs.readFileSync(new URL(`../src/${name}`, import.meta.url), 'utf8')).rules;
const page = sheet('pages/settings/settings.css');
const rows = sheet('widgets/settings-rows/settings-rows.css');

/** The declarations of `selector` outside every at-rule. */
const declsOf = (rules, selector) =>
  Object.fromEntries(rules.filter((r) => r.selector === selector && r.at.length === 0).flatMap((r) => r.decls));

test('(+) the list of sections is wide enough for its longest name with the mark, and does not wrap', () => {
  assert.equal(declsOf(page, '.set-nav').width, '16rem');
  assert.equal(declsOf(page, '.set-nav .tab')['white-space'], 'nowrap');
});

test('(+) the heading of a section starts where the text of its rows starts', () => {
  // A row is a border of 1 px and then its padding.
  assert.equal(declsOf(rows, '.set-row').border, '1px solid transparent');
  assert.equal(declsOf(rows, '.set-row').padding, 'var(--sp-2) var(--sp-3)');
  // The line under the rows of Terminal is inside them, so it is named too.
  const heading = declsOf(page, '.set-panel > h2, .set-panel > .set-sub, .set-rows > .set-sub');
  assert.equal(heading['padding-inline-start'], 'calc(var(--sp-3) + 1px)');
});
