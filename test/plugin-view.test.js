// public/plugin-view.js: sortIds and the filter's count line and spoken note, used by the plugin rows of public/ps.js.
// 0.6.0 (PS, P2a): pluginView and pluginSave left with the old "Choose plugins" dialog; the rows are covered in test/ps-view.test.js.
// No DOM. Plugin names are synthetic (`<name>@demo-market`).
import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import { sortIds, countText, filterNote } from '../public/plugin-view.js';

const A = 'alpha-lint@demo-market';
const B = 'beta-fmt@demo-market';
const C = 'Gamma-ci@other-market';
const D = 'delta@demo-market';
/** The counts part of a view, as ps-view rowsView() gives it. */
const view = (shown, total, on, installed) => ({ counts: { shown, total, on, installed } });

describe('sortIds, countText, filterNote', () => {
  test('(+) sortIds is A to Z without regard to case and leaves its input alone', () => {
    const input = [D, C, B, A];
    assert.deepEqual(sortIds(input), [A, B, D, C]);
    assert.deepEqual(input, [D, C, B, A]);
  });

  test('(+) the count line: "<on> on · <n> installed", filtered "Showing <k> of <n> · <on> on"', () => {
    assert.equal(countText(view(4, 4, 3, 4), ''), '3 on \u00b7 4 installed');
    assert.equal(countText(view(3, 4, 3, 4), 'demo'), 'Showing 3 of 4 \u00b7 3 on');
    assert.equal(countText(view(4, 4, 0, 4), ''), '0 on \u00b7 4 installed');
  });

  test('(−) a blank query counts as no filter, and a query with no match still reads "Showing 0 of n"', () => {
    assert.equal(countText(view(4, 4, 0, 4), '  '), '0 on \u00b7 4 installed');
    assert.equal(countText(view(0, 4, 1, 4), 'zzz'), 'Showing 0 of 4 \u00b7 1 on');
  });

  test('(+) the spoken note after typing: "<k> plugins shown", "1 plugin shown", "No plugin matches"', () => {
    assert.equal(filterNote(view(3, 4, 0, 4)), '3 plugins shown');
    assert.equal(filterNote(view(1, 4, 0, 4)), '1 plugin shown');
    assert.equal(filterNote(view(0, 4, 0, 4)), 'No plugin matches');
  });
});
