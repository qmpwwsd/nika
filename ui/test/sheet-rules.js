// What the control tests read out of the page's sheets.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { parseSheet } from './contrast.js';

const rulesOf = (file) => parseSheet(fs.readFileSync(new URL(`../src/styles/${file}`, import.meta.url), 'utf8')).rules;

const rules = rulesOf('components.css');
const tokens = new Map(rulesOf('tokens.css').flatMap((rule) => rule.decls));

/** Whether base.css has a rule of exactly `selector`. */
export const inBase = (selector) => rulesOf('base.css').some((rule) => rule.selector === selector);

/** The declarations of every rule of components.css whose selector list holds `selector`, merged. */
export function styleOf(selector) {
  return merged(rules, selector);
}

/** The same for the sheet `file` of styles/. */
export const styleOfSheet = (file, selector) => merged(rulesOf(file), selector);

function merged(list, selector) {
  const found = list.filter((rule) => rule.selector.split(/\s*,\s*/).includes(selector));
  assert.ok(found.length > 0, `no rule for ${selector}`);
  return Object.fromEntries(found.flatMap((rule) => rule.decls));
}

/** `value` in px: px itself, or a `var()` of a px token. */
export function px(value) {
  const name = /^var\((--[a-z0-9-]+)\)$/.exec(value ?? '')?.[1];
  const found = /^([\d.]+)px$/.exec(name ? tokens.get(name) : value);
  assert.ok(found, `no px: ${value}`);
  return Number(found[1]);
}
