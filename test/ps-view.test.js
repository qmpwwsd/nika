// 0.6.0 (PS, P2a): public/ps-view.js, the pure model of the plugin and skill rows on Settings (defaults) and in a project's "Plugins and
// skills" dialog: the state menu items, the state chips (own state, "Use Settings" with its result), the install and source chips, the
// rows with their filter and counts, the card's summary lines and the menu button's name. No DOM. Names are synthetic
// (`<name>@demo-market`). Design: design-060-ps.md section 6 (intro, 6.2, 6.6, 6.7) and 9.8.
import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import {
  PLUGIN_STATES, SKILL_STATES, stateItems, stateChip, installChip, rowsView, summaryText, menuName, rowNote,
} from '../public/ps-view.js';
import { countText, filterNote } from '../public/plugin-view.js';
// 0.6.0 (PSUX, 2a): the table's pure model (sort, filter, pages) is read through the namespace, so a missing export fails its own test
import * as PV from '../public/ps-view.js';

const A = 'alpha-lint@demo-market';
const B = 'beta-fmt@demo-market';
const C = 'Gamma-ci@other-market';
const GONE = 'lint-kit@demo-market';
const DOT = '\u00b7';
const rec = (id, o = {}) => ({ id, version: '1.0.0', user: false, here: null, other: false, ...o });

describe('state items (the menu of a row)', () => {
  test('(+) Settings: Not set, then the stored values; a project: Use Settings, then the same values', () => {
    assert.deepEqual(stateItems('settings', 'plugin'), [{ value: null, st: 'unset' }, { value: 'on', st: 'on' }, { value: 'off', st: 'off' }]);
    assert.deepEqual(stateItems('project', 'plugin'), [{ value: null, st: 'inherit' }, { value: 'on', st: 'on' }, { value: 'off', st: 'off' }]);
    assert.deepEqual(stateItems('settings', 'skill').map((i) => i.value), [null, 'on', 'name-only', 'user-invocable-only', 'off']);
    assert.deepEqual(stateItems('project', 'skill').map((i) => i.st), ['inherit', 'on', 'name-only', 'user-invocable-only', 'off']);
    assert.deepEqual([PLUGIN_STATES, SKILL_STATES], [['on', 'off'], ['on', 'name-only', 'user-invocable-only', 'off']]);
  });

  test('(\u2212) a plugin row never offers Name only or Slash only, at either level', () => {
    for (const level of ['settings', 'project']) {
      const values = stateItems(level, 'plugin').map((i) => i.value);
      assert.equal(values.includes('name-only'), false, level);
      assert.equal(values.includes('user-invocable-only'), false, level);
      assert.equal(values.length, 3, level);
    }
  });

  test('(\u2212) a plugin skill row has no state items (it follows its plugin), and an unknown kind has none either', () => {
    for (const level of ['settings', 'project']) {
      assert.deepEqual(stateItems(level, 'plugin-skill'), [], level);
      assert.deepEqual(stateItems(level, 'command'), [], level);
      assert.deepEqual(stateItems(level, undefined), [], level);
    }
  });
});

describe('state chips', () => {
  test('(+) every state at both levels has its own st, icon and label, and they are all different', () => {
    const chips = [
      stateChip('settings', 'skill', 'on'), stateChip('settings', 'skill', 'off'), stateChip('settings', 'skill', 'name-only'),
      stateChip('settings', 'skill', 'user-invocable-only'), stateChip('settings', 'skill', null), stateChip('project', 'skill', null, { state: 'on', from: 'settings' }),
    ];
    assert.deepEqual(chips.map((c) => [c.st, c.icon, c.label]), [
      ['on', 'check', 'On'], ['off', 'x', 'Off'], ['name-only', 'eye-off', 'Name only'], ['user-invocable-only', 'kbd', 'Slash only'],
      ['unset', 'm-unknown', 'Not set'], ['inherit', 'gear', 'Use Settings'],
    ]);
    for (const key of ['st', 'icon', 'label']) assert.equal(new Set(chips.map((c) => c[key])).size, chips.length, `${key} is distinct`);
    assert.deepEqual([stateChip('settings', 'plugin', 'on').st, stateChip('project', 'plugin', 'off').st], ['on', 'off'], 'a plugin uses the same chips');
    assert.equal(stateChip('settings', 'skill', 'off').srText, 'Off');
  });

  test('(+) Use Settings shows the gear segment and then the result chip ("Use Settings \u00b7 On"); an own state has no gear segment', () => {
    const inh = stateChip('project', 'plugin', null, { state: 'on', from: 'settings' });
    assert.deepEqual([inh.st, inh.icon, inh.label], ['inherit', 'gear', 'Use Settings']);
    assert.deepEqual([inh.result.st, inh.result.icon, inh.result.label], ['on', 'check', 'On']);
    assert.equal(inh.srText, `Use Settings ${DOT} On`);
    const skill = stateChip('project', 'skill', null, { state: 'user-invocable-only', from: 'settings' });
    assert.equal(skill.srText, `Use Settings ${DOT} Slash only`);
    const own = stateChip('project', 'plugin', 'on', { state: 'on', from: 'project' });
    assert.equal(own.st, 'on');
    assert.equal('result' in own, false, 'an own On is never drawn with the gear segment');
    assert.equal(own.srText, 'On');
    assert.equal('result' in stateChip('settings', 'plugin', null), false, 'Settings has no Use Settings');
  });

  test('(\u2212) Use Settings with no default is "Use Settings \u00b7 Not set"; a state that is not this kind\'s is treated as none', () => {
    const none = stateChip('project', 'skill', null, undefined);
    assert.deepEqual([none.st, none.result.st, none.srText], ['inherit', 'unset', `Use Settings ${DOT} Not set`]);
    assert.equal(stateChip('project', 'plugin', null, { state: 'name-only', from: 'settings' }).result.st, 'unset', 'a skill value never shows for a plugin');
    assert.equal(stateChip('project', 'plugin', null, { state: 'on', from: 'project' }).result.st, 'unset', 'only a Settings value is the inherited one');
    assert.equal(stateChip('settings', 'plugin', 'name-only').st, 'unset');
    assert.equal(stateChip('settings', 'skill', 'hidden').st, 'unset');
    assert.equal(stateChip('project', 'skill', '__proto__').st, 'inherit');
  });
});

describe('install and source chips (the section 6 table)', () => {
  const view = (chips) => chips.map((c) => [c.kind, c.icon, c.label, c.missing]);
  test('(+) project level: In this project, Installed for you, both side by side, Only in another project, Not installed', () => {
    assert.deepEqual(view(installChip(rec(A, { here: 'local' }), 'project')), [['here', 'folder', 'In this project', false]]);
    assert.deepEqual(view(installChip(rec(A, { here: 'project' }), 'project')), [['here', 'folder', 'In this project', false]], 'Q1 = A: one label for both scopes');
    assert.deepEqual(view(installChip(rec(A, { user: true }), 'project')), [['user', 'apps', 'Installed for you', false]]);
    assert.deepEqual(view(installChip(rec(A, { user: true, here: 'local' }), 'project')), [['here', 'folder', 'In this project', false], ['user', 'apps', 'Installed for you', false]]);
    assert.deepEqual(view(installChip(rec(A, { other: true }), 'project')), [['other', 'warn', 'Only in another project', true]]);
    assert.deepEqual(view(installChip(undefined, 'project')), [['missing', 'warn', 'Not installed', true]]);
  });

  test('(+) Settings level: Installed for you, In projects only, Not installed', () => {
    assert.deepEqual(view(installChip(rec(A, { user: true }), 'settings')), [['user', 'apps', 'Installed for you', false]]);
    assert.deepEqual(view(installChip(rec(A, { user: true, other: true }), 'settings')), [['user', 'apps', 'Installed for you', false]]);
    assert.deepEqual(view(installChip(rec(A, { other: true }), 'settings')), [['projects', 'folder', 'In projects only', false]]);
    assert.deepEqual(view(installChip(null, 'settings')), [['missing', 'warn', 'Not installed', true]]);
  });

  test('(\u2212) a here value at Settings, an unknown here, or a record with nothing true is not counted as installed here', () => {
    assert.deepEqual(view(installChip(rec(A, { here: 'local', other: true }), 'settings')), [['projects', 'folder', 'In projects only', false]]);
    assert.deepEqual(view(installChip(rec(A, { here: 'global' }), 'project')), [['missing', 'warn', 'Not installed', true]]);
    assert.deepEqual(view(installChip(rec(A), 'project')), [['missing', 'warn', 'Not installed', true]]);
    assert.deepEqual(view(installChip('nope', 'project')), [['missing', 'warn', 'Not installed', true]]);
  });
});

describe('rows, filter and counts', () => {
  const installed = [rec(B, { user: true }), rec(A, { here: 'local' }), rec(C, { other: true })];
  const skills = [
    { name: 'tidy', sources: ['user', 'project'], description: 'Tidy up', userInvocable: true, modelInvocable: true },
    { name: 'Alpha-notes', sources: ['user'], description: '', userInvocable: true, modelInvocable: false },
    { name: 'fmt', sources: [], plugin: B, description: 'from beta', userInvocable: true, modelInvocable: true },
    { name: 'lint', sources: [], plugin: A, description: 'from alpha', userInvocable: true, modelInvocable: true },
  ];

  test('(+) plugin rows: installed plus saved-but-gone, A to Z; each has its name, market, own state, chip and install chips', () => {
    const v = rowsView({ level: 'project', installed, skills, states: { plugins: { [GONE]: 'on', [B]: 'off' }, skills: {} }, effective: { plugins: { [GONE]: { state: 'on', from: 'project' }, [B]: { state: 'off', from: 'project' }, [A]: { state: 'on', from: 'settings' } }, skills: {} } });
    assert.deepEqual(v.plugins.rows.map((r) => r.id), [A, B, C, GONE]);
    const [a, b, c, gone] = v.plugins.rows;
    assert.deepEqual([a.name, a.market, a.state, a.chip.st, a.chip.result.st, a.install.map((x) => x.label), a.installed], ['alpha-lint', 'demo-market', null, 'inherit', 'on', ['In this project'], true]);
    assert.deepEqual([b.state, b.chip.st, b.install.map((x) => x.label)], ['off', 'off', ['Installed for you']]);
    assert.deepEqual([c.state, c.chip.result.st, c.install.map((x) => x.label)], [null, 'unset', ['Only in another project']]);
    assert.deepEqual([gone.state, gone.chip.st, gone.install.map((x) => x.label), gone.installed], ['on', 'on', ['Not installed'], false]);
  });

  test('(+) skill rows: user and project skills plus saved-but-not-found, A to Z, with source chips; plugin skills apart, in the server\'s order', () => {
    const v = rowsView({ level: 'settings', installed, skills, states: { plugins: {}, skills: { tidy: 'name-only', gone: 'off' } } });
    assert.deepEqual(v.skills.rows.map((r) => r.name), ['Alpha-notes', 'gone', 'tidy']);
    const [alpha, gone, tidy] = v.skills.rows;
    assert.deepEqual([alpha.state, alpha.chip.st, alpha.source.map((x) => x.label), alpha.found], [null, 'unset', ['Yours'], true]);
    assert.deepEqual([gone.chip.st, gone.source.map((x) => [x.label, x.icon, x.missing]), gone.found], ['off', [['Not found', 'warn', true]], false]);
    assert.deepEqual([tidy.chip.st, tidy.source.map((x) => [x.label, x.icon]), tidy.description], ['name-only', [['Yours', 'apps'], ['This project', 'folder']], 'Tidy up']);
    assert.deepEqual(v.pluginSkills.rows.map((r) => [r.name, r.plugin, r.source.map((x) => [x.label, x.icon])]), [['fmt', B, [[B, 'grid']]], ['lint', A, [[A, 'grid']]]]);
    assert.equal(v.pluginSkills.rows.some((r) => 'chip' in r), false, 'a plugin skill has no state chip');
  });

  test('(+) the filter is a case-insensitive substring of the plugin id; counts give shown, total, on (own or from Settings) and installed for countText', () => {
    const v = rowsView({ level: 'project', installed, states: { plugins: { [B]: 'on' } }, effective: { plugins: { [B]: { state: 'on', from: 'project' }, [A]: { state: 'on', from: 'settings' }, [C]: { state: 'off', from: 'settings' } } }, query: '  DEMO ' });
    assert.deepEqual(v.plugins.rows.filter((r) => r.shown).map((r) => r.id), [A, B]);
    assert.deepEqual(v.plugins.counts, { shown: 2, total: 3, on: 2, installed: 3 });
    assert.equal(countText(v.plugins, ' DEMO '), `Showing 2 of 3 ${DOT} 2 on`);
    assert.equal(countText(rowsView({ level: 'project', installed, states: {}, effective: {} }).plugins, ''), `0 on ${DOT} 3 installed`);
    assert.equal(filterNote(v.plugins), '2 plugins shown');
    assert.equal(filterNote(rowsView({ installed, query: 'zzz' }).plugins), 'No plugin matches');
    assert.equal(rowsView({ installed, query: '.*' }).plugins.counts.shown, 0, 'a regular expression character is plain text');
  });

  // 0.6.0 (PS, P2AF): a user or project row's name is its folder (the key); the frontmatter name comes as menuName; a folder nika cannot
  // name comes as a read-only row (settable false)
  const keyed = [
    { name: 'odd-folder', menuName: 'odd-name', sources: ['project'], description: 'Odd', userInvocable: true, modelInvocable: true },
    { name: 'odd X', menuName: 'odd-skill', settable: false, sources: ['project'], description: 'Escaped', userInvocable: true, modelInvocable: true },
    { name: 'plain', sources: ['user'], description: '', userInvocable: true, modelInvocable: true },
  ];

  test('(+) skill rows carry menuName and settable; a read-only row sits in the A to Z order with its source chips, no state and no chip', () => {
    const v = rowsView({ level: 'project', skills: keyed, states: { skills: { 'odd-folder': 'off' } }, effective: { skills: { 'odd-folder': { state: 'off', from: 'project' } } } });
    assert.deepEqual(v.skills.rows.map((r) => [r.name, r.menuName, r.settable, r.state, r.found]), [
      ['odd X', 'odd-skill', false, null, true], ['odd-folder', 'odd-name', true, 'off', true], ['plain', null, true, null, true],
    ]);
    const [ro, odd] = v.skills.rows;
    assert.equal('chip' in ro, false, 'a read-only row has no state chip');
    assert.deepEqual([ro.source.map((x) => x.label), ro.description], [['This project'], 'Escaped']);
    assert.deepEqual([odd.chip.st, odd.source.map((x) => x.label)], ['off', ['This project']]);
  });

  test('(\u2212) a read-only row never takes a saved state: a saved key that equals its shown name is its own "Not found" row; menuName that is not text is none', () => {
    const v = rowsView({
      level: 'settings',
      skills: [{ name: 'odd', settable: false, sources: ['project'], description: 'Trailing space' }, { name: 'p', menuName: '', sources: ['user'] }, { name: 'q', menuName: 5, sources: ['user'] }],
      states: { skills: { odd: 'on' } },
    });
    assert.deepEqual(v.skills.rows.map((r) => [r.name, r.settable, r.state, r.found, r.menuName]), [
      ['odd', true, 'on', false, null], ['odd', false, null, true, null], ['p', true, null, true, null], ['q', true, null, true, null],
    ]);
    assert.deepEqual(v.skills.rows[0].source.map((x) => x.label), ['Not found']);
  });

  test('(\u2212) no data at all gives empty rows; entries that are not records, bad ids and states of the wrong kind are left out', () => {
    const empty = rowsView({});
    assert.deepEqual([empty.plugins.rows, empty.skills.rows, empty.pluginSkills.rows], [[], [], []]);
    assert.deepEqual(empty.plugins.counts, { shown: 0, total: 0, on: 0, installed: 0 });
    const odd = rowsView({ level: 'settings', installed: [null, 'x', { id: 5 }, rec(A)], skills: [null, { name: 3, sources: [] }, { name: 'ok', sources: 'user' }], states: { plugins: { [B]: 'name-only' }, skills: { bad: 'hidden' } } });
    assert.deepEqual(odd.plugins.rows.map((r) => [r.id, r.state]), [[A, null], [B, null]]);
    assert.deepEqual(odd.skills.rows.map((r) => [r.name, r.state]), [['bad', null]]);
  });
});

describe('the card summary, the menu name and the row note', () => {
  test('(+) "2 on \u00b7 1 off (1 from Settings)" and "3 set (2 from Settings)"; nothing gives "none set"', () => {
    const eff = {
      plugins: { [A]: { state: 'on', from: 'settings' }, [B]: { state: 'on', from: 'project' }, [C]: { state: 'off', from: 'project' } },
      skills: { a: { state: 'on', from: 'settings' }, b: { state: 'off', from: 'settings' }, c: { state: 'name-only', from: 'project' } },
    };
    assert.deepEqual(summaryText(eff), { plugins: `2 on ${DOT} 1 off (1 from Settings)`, skills: '3 set (2 from Settings)' });
    assert.deepEqual(summaryText({ plugins: { [A]: { state: 'off', from: 'project' } }, skills: { a: { state: 'on', from: 'project' } } }), { plugins: '1 off', skills: '1 set' });
    assert.deepEqual(summaryText({ plugins: {}, skills: {} }), { plugins: 'none set', skills: 'none set' });
  });

  test('(\u2212) a missing or odd effective map counts nothing', () => {
    assert.deepEqual(summaryText(undefined), { plugins: 'none set', skills: 'none set' });
    assert.deepEqual(summaryText({ plugins: { [A]: { state: 'name-only', from: 'project' }, [B]: null }, skills: { a: { state: 'x' } } }), { plugins: 'none set', skills: 'none set' });
  });

  test('(+) the menu button is named "<name>: <state>, <from Settings | set for this project | default>"; the row note says the same at a project', () => {
    assert.equal(menuName('settings', A, stateChip('settings', 'plugin', 'on'), 'on'), `${A}: On, default`);
    assert.equal(menuName('project', A, stateChip('project', 'plugin', 'off'), 'off'), `${A}: Off, set for this project`);
    assert.equal(menuName('project', 'tidy', stateChip('project', 'skill', null, { state: 'name-only', from: 'settings' }), null), `tidy: Use Settings ${DOT} Name only, from Settings`);
    assert.deepEqual([rowNote('project', 'on'), rowNote('project', null), rowNote('settings', 'on'), rowNote('settings', null)], ['set for this project', 'from Settings', null, null]);
  });
});

/* ---------- 0.6.0 (PSUX, 2a): the table's model. Design: design-060-psux.md 2.2 to 2.6, 2.12, 8.7 ---------- */

const D = 'delta-x@team-tools';
const EN = '\u2013';
// Settings: A on, B off, C unset, D unset, GONE saved "on" but not installed
const pluginWhole = (level = 'settings', extra = {}) => rowsView({
  level,
  installed: [rec(A, { user: true }), rec(B, { user: true }), rec(C, { user: true }), rec(D, { user: true })],
  states: level === 'project' ? { plugins: { [B]: 'off', [C]: 'on' }, skills: {} } : { plugins: { [A]: 'on', [B]: 'off', [GONE]: 'on' }, skills: {} },
  effective: level === 'project' ? { plugins: { [A]: { state: 'on', from: 'settings' }, [B]: { state: 'off', from: 'project' }, [C]: { state: 'on', from: 'project' } }, skills: {} } : undefined,
  ...extra,
});
const pluginList = (level, extra) => pluginWhole(level, extra).plugins;
const ids = (rows) => rows.map((r) => r.id);

describe('rowChips (2.3): only the exception chips', () => {
  const chipsOf = (rec2, level) => PV.rowChips({ install: installChip(rec2, level) }, level).map((c) => c.label);
  test('(+) a project row shows In this project, Only in another project or Not installed; Settings shows In projects only or Not installed', () => {
    assert.deepEqual(chipsOf(rec(A, { here: 'local' }), 'project'), ['In this project']);
    assert.deepEqual(chipsOf(rec(A, { here: 'project', user: true }), 'project'), ['In this project'], 'both scopes: In this project only');
    assert.deepEqual(chipsOf(rec(A, { other: true }), 'project'), ['Only in another project']);
    assert.deepEqual(chipsOf(undefined, 'project'), ['Not installed']);
    assert.deepEqual(chipsOf(rec(A, { other: true }), 'settings'), ['In projects only']);
    assert.deepEqual(chipsOf(null, 'settings'), ['Not installed']);
  });
  test('(\u2212) a plugin installed for you only has no chip, at either level; a row with no install list has none', () => {
    assert.deepEqual(chipsOf(rec(A, { user: true }), 'settings'), []);
    assert.deepEqual(chipsOf(rec(A, { user: true }), 'project'), []);
    assert.deepEqual(PV.rowChips({}, 'project'), []);
    assert.deepEqual(PV.rowChips(null, 'settings'), []);
  });
});

describe('page size (2.12)', () => {
  test('(+) 10 by default; 10, 25, 50 and 100 are the only sizes, as a number or as a select\'s text', () => {
    assert.deepEqual(PV.PAGE_SIZES, [10, 25, 50, 100]);
    assert.equal(PV.DEFAULT_PAGE_SIZE, 10);
    assert.deepEqual([10, 25, 50, 100, '25', '100'].map(PV.pageSize), [10, 25, 50, 100, 25, 100]);
  });
  test('(\u2212) a forged size falls back to 10', () => {
    for (const bad of [0, 7, 101, -10, 25.5, '999', 'x', '', null, undefined, NaN, {}, [25]]) assert.equal(PV.pageSize(bad), 10, String(bad));
  });
});

describe('sortRows (2.4): every column, both directions', () => {
  test('(+) Plugin A to Z and Z to A with the case-folding compare; ties by id', () => {
    const rows = pluginList().rows;
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'name', dir: 'asc' }, 'settings')), [A, B, D, C, GONE], 'alpha, beta, delta, Gamma, lint');
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'name', dir: 'desc' }, 'settings')), [GONE, C, D, B, A]);
    const same = [{ id: 'x@m2', name: 'x', market: 'm2' }, { id: 'x@m1', name: 'x', market: 'm1' }];
    assert.deepEqual(ids(PV.sortRows(same, { col: 'name', dir: 'desc' }, 'settings')), ['x@m1', 'x@m2'], 'ties keep id A to Z in both directions');
  });

  test('(+) Marketplace A to Z / Z to A, ties by name A to Z in both directions', () => {
    const rows = pluginList().rows;
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'market', dir: 'asc' }, 'settings')), [A, B, GONE, C, D]);
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'market', dir: 'desc' }, 'settings')), [D, C, A, B, GONE]);
  });

  test('(+) State on first: On, Name only, Slash only, Off, Not set; Not set first when reversed; ties by name', () => {
    const rows = pluginList().rows;
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'state', dir: 'asc' }, 'settings')), [A, GONE, B, D, C]);
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'state', dir: 'desc' }, 'settings')), [D, C, B, A, GONE]);
    assert.deepEqual(PV.STATE_ORDER, ['on', 'name-only', 'user-invocable-only', 'off', 'unset']);
    const skills = rowsView({ level: 'settings', skills: ['s-off', 's-slash', 's-none', 's-name', 's-on'].map((name) => ({ name, sources: ['user'] })), states: { skills: { 's-off': 'off', 's-slash': 'user-invocable-only', 's-name': 'name-only', 's-on': 'on' } } }).skills.rows;
    assert.deepEqual(PV.sortRows(skills, { col: 'state', dir: 'asc' }, 'settings').map((r) => r.name), ['s-on', 's-name', 's-slash', 's-off', 's-none']);
  });

  test('(+) at a project the state is the one the row shows, and rows set here come before rows that use Settings within one state', () => {
    const rows = pluginList('project').rows;
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'state', dir: 'asc' }, 'project')), [C, A, B, D], 'on (set here), on (Settings), off, Not set (Settings)');
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'state', dir: 'desc' }, 'project')), [D, B, A, C], 'the whole order reversed');
    assert.deepEqual(PV.stateKey(rows.find((r) => r.id === A)), 'on');
    assert.deepEqual(PV.stateKey(rows.find((r) => r.id === D)), 'unset');
    assert.deepEqual(PV.stateKey(pluginList().rows.find((r) => r.id === B)), 'off');
  });

  test('(+) Source sorts by its label (Not found, This project, Yours); a row with no switcher stays last in both directions', () => {
    const v = rowsView({
      level: 'project',
      skills: [
        { name: 'mine', sources: ['user'] }, { name: 'ours', sources: ['project'] }, { name: 'odd X', settable: false, sources: ['user'] },
      ],
      states: { skills: { gone: 'on' } },
    });
    const rows = v.skills.rows;
    assert.deepEqual(PV.sortRows(rows, { col: 'source', dir: 'asc' }, 'project').map((r) => r.name), ['gone', 'ours', 'mine', 'odd X']);
    assert.deepEqual(PV.sortRows(rows, { col: 'source', dir: 'desc' }, 'project').map((r) => r.name), ['mine', 'ours', 'gone', 'odd X']);
    assert.deepEqual(PV.sortRows(rows, { col: 'name', dir: 'asc' }, 'project').map((r) => r.name), ['gone', 'mine', 'ours', 'odd X']);
    assert.deepEqual(PV.sortRows(rows, { col: 'name', dir: 'desc' }, 'project').map((r) => r.name), ['ours', 'mine', 'gone', 'odd X']);
    assert.deepEqual(PV.sortRows(rows, { col: 'state', dir: 'desc' }, 'project').at(-1).name, 'odd X');
  });

  test('(\u2212) an unknown column or direction is name A to Z; the input is not changed; no rows give none', () => {
    const rows = pluginList().rows;
    const before = ids(rows);
    const byName = ids(PV.sortRows(rows, { col: 'name', dir: 'asc' }, 'settings'));
    for (const bad of [{ col: 'description', dir: 'asc' }, { col: 'nope', dir: 'desc' }, { col: '__proto__', dir: 'desc' }, {}, null, undefined, 'state']) assert.deepEqual(ids(PV.sortRows(rows, bad, 'settings')), byName, String(JSON.stringify(bad)));
    assert.deepEqual(ids(PV.sortRows(rows, { col: 'name', dir: 'sideways' }, 'settings')), byName);
    assert.deepEqual(ids(rows), before, 'a new array');
    assert.deepEqual(PV.sortRows([], { col: 'state', dir: 'desc' }, 'project'), []);
    assert.deepEqual(PV.sortRows(null, { col: 'name', dir: 'asc' }, 'project'), []);
  });
});

describe('plugin-skill groups (2.4)', () => {
  const skillList = (level = 'settings') => rowsView({
    level,
    installed: [rec(A, { user: true }), rec(B, { user: true }), rec(C, { user: true })],
    skills: [
      { name: 'tidy', sources: ['user'], description: 'Tidy up' },
      { name: 'fmt', sources: [], plugin: B, description: 'Format' }, { name: 'zap', sources: [], plugin: B, description: 'Zap it' },
      { name: 'lint', sources: [], plugin: A, description: 'Lint' }, { name: 'cov', sources: [], plugin: C, description: 'Coverage' },
    ],
    states: { plugins: { [A]: 'on', [B]: 'off' }, skills: {} },
  }).pluginSkills;

  test('(+) rowsView groups the plugin skills by plugin, in first-seen order, each with the plugin\'s own chip at this level', () => {
    const g = skillList().groups;
    assert.deepEqual(g.map((x) => [x.key, x.plugin, x.name, x.chip.st, x.rows.map((r) => r.name)]), [
      ['group:' + B, B, 'beta-fmt', 'off', ['fmt', 'zap']], ['group:' + A, A, 'alpha-lint', 'on', ['lint']], ['group:' + C, C, 'Gamma-ci', 'unset', ['cov']],
    ]);
    assert.deepEqual(skillList().rows.map((r) => r.key), [`plugin-skill:${B}:fmt`, `plugin-skill:${B}:zap`, `plugin-skill:${A}:lint`, `plugin-skill:${C}:cov`]);
    const proj = skillList('project').groups;
    assert.deepEqual(proj.map((x) => [x.chip.st, x.chip.result?.st]), [['off', undefined], ['on', undefined], ['inherit', 'unset']]);
  });

  test('(+) sortGroups: by plugin name for Skill and Source, by the plugin\'s own state for State; the direction applies; rows inside follow a Skill sort only', () => {
    const g = skillList().groups;
    const order = (sort) => PV.sortGroups(g, sort, 'settings').map((x) => x.plugin);
    assert.deepEqual(order({ col: 'name', dir: 'asc' }), [A, B, C]);
    assert.deepEqual(order({ col: 'name', dir: 'desc' }), [C, B, A]);
    assert.deepEqual(order({ col: 'source', dir: 'asc' }), [A, B, C]);
    assert.deepEqual(order({ col: 'source', dir: 'desc' }), [C, B, A]);
    assert.deepEqual(order({ col: 'state', dir: 'asc' }), [A, B, C], 'on, off, Not set');
    assert.deepEqual(order({ col: 'state', dir: 'desc' }), [C, B, A], 'Not set first');
    const inner = (sort) => PV.sortGroups(g, sort, 'settings').find((x) => x.plugin === B).rows.map((r) => r.name);
    assert.deepEqual(inner({ col: 'name', dir: 'asc' }), ['fmt', 'zap']);
    assert.deepEqual(inner({ col: 'name', dir: 'desc' }), ['zap', 'fmt'], 'a Skill sort reverses the skills');
    assert.deepEqual(inner({ col: 'source', dir: 'desc' }), ['fmt', 'zap'], 'any other sort keeps A to Z');
    assert.deepEqual(inner({ col: 'state', dir: 'desc' }), ['fmt', 'zap']);
  });

  test('(+) ties between groups go by plugin name A to Z in both directions (State sort at a project)', () => {
    const g = skillList('project').groups; // B off (own), A on (own), C inherit + unset
    const order = (dir) => PV.sortGroups(g, { col: 'state', dir }, 'project').map((x) => x.plugin);
    assert.deepEqual(order('asc'), [A, B, C]);
    assert.deepEqual(order('desc'), [C, B, A]);
    const tie = [{ key: 'group:x@m', plugin: 'x@m', name: 'x', chip: stateChip('settings', 'plugin', 'on'), rows: [] }, { key: 'group:a@m', plugin: 'a@m', name: 'a', chip: stateChip('settings', 'plugin', 'on'), rows: [] }];
    assert.deepEqual(PV.sortGroups(tie, { col: 'state', dir: 'desc' }, 'settings').map((x) => x.name), ['a', 'x']);
  });

  test('(\u2212) an unknown column is name A to Z; the input groups and their rows are not changed; no groups give none', () => {
    const g = skillList().groups;
    const before = JSON.stringify(g.map((x) => [x.plugin, x.rows.map((r) => r.name)]));
    assert.deepEqual(PV.sortGroups(g, { col: 'bogus', dir: 'desc' }, 'settings').map((x) => x.plugin), [A, B, C]);
    assert.equal(JSON.stringify(g.map((x) => [x.plugin, x.rows.map((r) => r.name)])), before);
    assert.deepEqual(PV.sortGroups([], { col: 'name', dir: 'asc' }, 'project'), []);
    assert.deepEqual(PV.sortGroups(undefined, { col: 'name', dir: 'asc' }, 'project'), []);
  });

  test('(+) listEntries: the other rows first, then the groups, in both directions; one entry per row and per group', () => {
    const v = rowsView({
      level: 'settings', installed: [rec(A, { user: true }), rec(B, { user: true })],
      skills: [{ name: 'zed', sources: ['user'] }, { name: 'abe', sources: ['user'] }, { name: 'fmt', sources: [], plugin: B }, { name: 'lint', sources: [], plugin: A }],
    });
    const keys = (sort) => PV.listEntries(v, 'skill', sort, 'settings').map((e) => `${e.type}:${e.key}`);
    assert.deepEqual(keys({ col: 'name', dir: 'asc' }), ['row:skill:abe', 'row:skill:zed', `group:group:${A}`, `group:group:${B}`]);
    assert.deepEqual(keys({ col: 'name', dir: 'desc' }), ['row:skill:zed', 'row:skill:abe', `group:group:${B}`, `group:group:${A}`]);
    const p = PV.listEntries(pluginWhole(), 'plugin', { col: 'name', dir: 'asc' }, 'settings');
    assert.deepEqual(p.map((e) => e.type), ['row', 'row', 'row', 'row', 'row']);
    assert.equal(p[0].row.id, A);
  });

  test('(\u2212) listEntries leaves out rows and groups the filter hides, and a group with no skill left', () => {
    const v = rowsView({
      level: 'settings', installed: [rec(A, { user: true }), rec(B, { user: true })],
      skills: [{ name: 'abe', sources: ['user'] }, { name: 'fmt', sources: [], plugin: B }, { name: 'lint', sources: [], plugin: A }],
      filters: { query: 'lint' },
    });
    assert.deepEqual(PV.listEntries(v, 'skill', { col: 'name', dir: 'asc' }, 'settings').map((e) => e.key), [`group:${A}`]);
    const hid = rowsView({ level: 'settings', installed: [rec(A, { user: true })], skills: [{ name: 'abe', sources: ['user'] }, { name: 'lint', sources: [], plugin: A }], filters: { state: 'on' }, states: { skills: { abe: 'on' } } });
    assert.deepEqual(PV.listEntries(hid, 'skill', { col: 'name', dir: 'asc' }, 'settings').map((e) => e.key), ['skill:abe'], 'a State filter hides every plugin skill');
  });
});

describe('filters and counts (2.6)', () => {
  test('(+) the State filter: a stored value at Settings; the shown value or where it is set at a project', () => {
    const s = rowsView({ level: 'settings', installed: [A, B, C, D].map((id) => rec(id, { user: true })), states: { plugins: { [A]: 'on', [B]: 'off' }, skills: {} }, filters: { state: 'unset' } }).plugins;
    assert.deepEqual(ids(s.rows.filter((r) => r.shown)), [D, C], 'delta before Gamma');
    const p = (state) => ids(pluginList('project', { filters: { state } }).rows.filter((r) => r.shown));
    assert.deepEqual(p('on'), [A, C], 'Use Settings with On counts as On');
    assert.deepEqual(p('here'), [B, C], 'Set for this project');
    assert.deepEqual(p('inherit'), [A, D], 'Use Settings');
    assert.deepEqual(p('unset'), [D]);
    assert.deepEqual(p(''), [A, B, D, C]);
  });

  test('(+) the Marketplace filter: one marketplace, or Not installed; filters and the text combine', () => {
    const rows = (filters) => ids(pluginList('settings', { filters }).rows.filter((r) => r.shown));
    assert.deepEqual(rows({ source: 'market:demo-market' }), [A, B, GONE]);
    assert.deepEqual(rows({ source: 'missing' }), [GONE]);
    assert.deepEqual(rows({ source: 'market:demo-market', state: 'on' }), [A, GONE]);
    assert.deepEqual(rows({ source: 'market:demo-market', state: 'on', query: 'lint-k' }), [GONE]);
    assert.deepEqual(rows({ query: 'ALPHA' }), [A]);
  });

  test('(+) every option shows what it would give with the other filters kept (plugins: State and Marketplace)', () => {
    const v = pluginList('settings', { filters: { state: 'on' } });
    assert.deepEqual(v.options.state, { '': 5, on: 2, 'name-only': 0, 'user-invocable-only': 0, off: 1, unset: 2 }, 'the State options ignore the State filter');
    assert.deepEqual(v.options.source, { '': 2, missing: 1, 'market:demo-market': 2, 'market:other-market': 0, 'market:team-tools': 0 }, 'the Marketplace options keep the State filter');
    assert.deepEqual(v.markets, ['demo-market', 'other-market', 'team-tools']);
    const q = pluginList('settings', { filters: { query: 'lint' } });
    assert.deepEqual([q.options.state[''], q.options.state.on, q.options.source['market:demo-market']], [2, 2, 2]);
  });

  test('(+) project options also count Set for this project and Use Settings', () => {
    const v = pluginList('project');
    assert.deepEqual([v.options.state.here, v.options.state.inherit, v.options.state['']], [2, 2, 4]);
    assert.equal('here' in pluginList('settings').options.state, false, 'Settings has no "set where"');
  });

  test('(+) counts: shown, total, on and installed follow all three filters; the options and totals never depend on the sort or the page', () => {
    const v = pluginList('settings', { filters: { state: 'off' } });
    assert.deepEqual(v.counts, { shown: 1, total: 5, on: 2, installed: 4 });
    assert.equal(PV.showingText(v.counts, { state: 'off' }), 'Showing 1 of 5');
    assert.equal(PV.showingText(v.counts, { query: '  ' }), '', 'no filter: no line');
    assert.equal(PV.showingText(v.counts, { source: 'missing' }), 'Showing 1 of 5');
    assert.equal(PV.showingText(v.counts, { query: 'a' }), 'Showing 1 of 5');
  });

  test('(\u2212) a forged filter value counts as All; a regular expression is plain text', () => {
    const all = ids(pluginList().rows.filter((r) => r.shown));
    for (const f of [{ state: 'bogus' }, { state: '__proto__' }, { source: 'market:nope' }, { source: 'x' }, { state: 5 }, { source: null }]) {
      const got = ids(pluginList('settings', { filters: f }).rows.filter((r) => r.shown));
      if (f.source === 'market:nope') assert.deepEqual(got, [], 'an unknown marketplace matches nothing');
      else assert.deepEqual(got, all, JSON.stringify(f));
    }
    assert.deepEqual(ids(pluginList('project', { filters: { state: 'here' } }).rows.filter((r) => r.shown)), [B, C]);
    assert.deepEqual(ids(pluginList('settings', { filters: { state: 'here' } }).rows.filter((r) => r.shown)), all, 'Set for this project does not exist at Settings');
    assert.equal(pluginList('settings', { filters: { query: '.*' } }).counts.shown, 0);
  });

  test('(+) skills: Source filter, query over the folder, menu name, description and plugin; plugin skills in groups with n of m', () => {
    const mk = (filters) => rowsView({
      level: 'project', installed: [rec(A, { user: true }), rec(B, { user: true })],
      skills: [
        { name: 'mine', sources: ['user'], description: 'Tidy my files' }, { name: 'ours', menuName: 'team-tidy', sources: ['project'], description: 'x' },
        { name: 'odd X', settable: false, sources: ['project'], description: 'y' },
        { name: 'fmt', sources: [], plugin: B, description: 'Format code' }, { name: 'zap', sources: [], plugin: B, description: 'Tidy zap' }, { name: 'lint', sources: [], plugin: A, description: 'Lint' },
      ],
      states: { plugins: {}, skills: { gone: 'on' } }, filters,
    });
    const shownOf = (filters) => {
      const w = mk(filters);
      return [w.skills.rows.filter((r) => r.shown).map((r) => r.name), w.pluginSkills.groups.map((g) => `${g.name}:${g.shown}/${g.total}`), w.skills.counts];
    };
    assert.deepEqual(shownOf({ query: 'tidy' }).slice(0, 2), [['mine', 'ours'], ['beta-fmt:1/2', 'alpha-lint:0/1']], 'description, menu name and plugin skills');
    assert.deepEqual(shownOf({ source: 'project' }).slice(0, 2), [['odd X', 'ours'], ['beta-fmt:0/2', 'alpha-lint:0/1']], 'the model keeps A to Z; the sort puts a read-only row last');
    assert.deepEqual(shownOf({ source: 'user' })[0], ['mine']);
    assert.deepEqual(shownOf({ source: 'plugin' }).slice(0, 2), [[], ['beta-fmt:2/2', 'alpha-lint:1/1']]);
    assert.deepEqual(shownOf({ source: 'readonly' })[0], ['odd X']);
    assert.deepEqual(shownOf({ source: 'missing' })[0], ['gone']);
    assert.deepEqual(shownOf({ query: 'lint' })[1], ['beta-fmt:0/2', 'alpha-lint:1/1'], 'the plugin id is part of the text');
    assert.deepEqual(shownOf({ query: 'beta-fmt' })[1], ['beta-fmt:2/2', 'alpha-lint:0/1']);
    assert.deepEqual(mk().skills.counts, { shown: 7, total: 7 }, 'own rows and plugin skills, each once');
    assert.deepEqual(shownOf({ query: 'tidy' })[2], { shown: 3, total: 7 });
  });

  test('(\u2212) a State filter hides every plugin skill and the Source options say how many are left; Not found and read-only rows have no state to match', () => {
    const v = rowsView({
      level: 'settings', installed: [rec(A, { user: true })],
      skills: [{ name: 'mine', sources: ['user'] }, { name: 'odd X', settable: false, sources: ['user'] }, { name: 'lint', sources: [], plugin: A }],
      states: { plugins: {}, skills: { mine: 'on' } }, filters: { state: 'on' },
    });
    assert.deepEqual(v.skills.rows.filter((r) => r.shown).map((r) => r.name), ['mine']);
    assert.deepEqual(v.pluginSkills.groups.map((g) => g.shown), [0]);
    assert.equal(v.pluginSkills.hiddenByState, true);
    assert.equal(rowsView({ level: 'settings', skills: [{ name: 'q', sources: ['user'] }] }).pluginSkills.hiddenByState, false);
    assert.deepEqual(v.skills.options.state, { '': 3, on: 1, 'name-only': 0, 'user-invocable-only': 0, off: 0, unset: 0 }, 'plugin skills and read-only rows count only under All');
    assert.deepEqual(v.skills.options.source, { '': 1, project: 0, user: 1, plugin: 0, readonly: 0, missing: 0 });
  });

  test('(+) a group is open while a text filter matches one of its skills (hit); a State filter alone never opens one', () => {
    const w = (filters) => rowsView({ level: 'settings', installed: [rec(A, { user: true })], skills: [{ name: 'lint', sources: [], plugin: A }, { name: 'fix', sources: [], plugin: A }], filters }).pluginSkills.groups[0];
    assert.equal(w({ query: 'fix' }).hit, true);
    assert.deepEqual([w({ query: 'fix' }).shown, w({ query: 'fix' }).total], [1, 2]);
    assert.equal(w({}).hit, false);
    assert.equal(w({ query: 'zzz' }).hit, false);
    assert.equal(w({ source: 'plugin' }).hit, false);
  });
});

describe('pages (2.12)', () => {
  const list = (n) => Array.from({ length: n }, (_, i) => `e${i + 1}`);
  test('(+) pageEntries gives one page of the filtered, sorted list with its range and total', () => {
    const p2 = PV.pageEntries(list(25), 2, 10);
    assert.deepEqual([p2.items[0], p2.items.length, p2.page, p2.pages, p2.from, p2.to, p2.total], ['e11', 10, 2, 3, 11, 20, 25]);
    const p3 = PV.pageEntries(list(25), 3, 10);
    assert.deepEqual([p3.items, p3.from, p3.to], [['e21', 'e22', 'e23', 'e24', 'e25'], 21, 25]);
    assert.deepEqual([PV.pageEntries(list(25), 1, 25).items.length, PV.pageEntries(list(25), 1, 100).pages], [25, 1]);
    assert.deepEqual([PV.pageEntries(list(10), 1, 10).pages, PV.pageEntries(list(11), 1, 10).pages], [1, 2]);
  });
  test('(+) a page past the end clamps to the last one; a page below 1 or not a number is page 1; a size that is not offered is 10', () => {
    assert.equal(PV.pageEntries(list(25), 99, 10).page, 3);
    for (const bad of [0, -3, NaN, 'x', null, undefined, 1.5]) assert.equal(PV.pageEntries(list(25), bad, 10).page, 1, String(bad));
    const odd = PV.pageEntries(list(25), 1, 7);
    assert.deepEqual([odd.items.length, odd.pages], [10, 3]);
    assert.deepEqual(PV.pageEntries(list(25), 1, '25').items.length, 25);
  });
  test('(\u2212) an empty list is page 1 of 1 with no items and no range; the input is not changed', () => {
    const e = PV.pageEntries([], 3, 25);
    assert.deepEqual([e.items, e.page, e.pages, e.from, e.to, e.total], [[], 1, 1, 0, 0, 0]);
    const src = list(12);
    PV.pageEntries(src, 2, 10).items.pop();
    assert.equal(src.length, 12);
    assert.equal(PV.pageEntries(null, 1, 10).total, 0);
  });
  test('(+) a group is one entry and is never split: ten entries are ten groups however many skills they hold', () => {
    const g = (n) => ({ type: 'group', key: `group:p${n}`, group: { rows: Array.from({ length: 30 }, (_, i) => ({ name: `s${i}` })) } });
    const entries = Array.from({ length: 12 }, (_, i) => g(i));
    const page = PV.pageEntries(entries, 1, 10);
    assert.equal(page.items.length, 10);
    assert.equal(page.items.reduce((n, e) => n + e.group.rows.length, 0), 300, 'every skill of a shown group is shown');
    assert.equal(page.total, 12, 'its skills never count');
  });
  test('(+) a size change keeps the first visible entry on screen: page = floor(first index / new size) + 1', () => {
    assert.equal(PV.pageOfIndex(20, 25), 1);
    assert.equal(PV.pageOfIndex(20, 10), 3);
    assert.equal(PV.pageOfIndex(25, 10), 3);
    assert.equal(PV.pageOfIndex(30, 10), 4);
    assert.equal(PV.pageOfIndex(0, 100), 1);
    assert.equal(PV.pageOfIndex(20, 9), 3, 'a size that is not offered counts as 10');
    assert.equal(PV.firstIndex(3, 10), 20);
    assert.equal(PV.firstIndex(1, 25), 0);
    assert.equal(PV.pageOfIndex(-5, 10), 1);
    assert.equal(PV.pageOfIndex('x', 10), 1);
  });
});

describe('page numbers (2.12)', () => {
  test('(+) at most 7 slots: the first, the last, the current one and its neighbours, 0 for a gap', () => {
    assert.deepEqual(PV.pageNumbers(1, 12), [1, 2, 3, 4, 0, 12]);
    assert.deepEqual(PV.pageNumbers(3, 12), [1, 2, 3, 4, 0, 12]);
    assert.deepEqual(PV.pageNumbers(4, 12), [1, 0, 3, 4, 5, 0, 12]);
    assert.deepEqual(PV.pageNumbers(6, 12), [1, 0, 5, 6, 7, 0, 12]);
    assert.deepEqual(PV.pageNumbers(10, 12), [1, 0, 9, 10, 11, 12]);
    assert.deepEqual(PV.pageNumbers(12, 12), [1, 0, 9, 10, 11, 12]);
    for (let p = 1; p <= 40; p += 1) assert.ok(PV.pageNumbers(p, 40).length <= 7, `page ${p}`);
    for (let p = 1; p <= 40; p += 1) assert.ok(PV.pageNumbers(p, 40).includes(p) && PV.pageNumbers(p, 40).includes(1) && PV.pageNumbers(p, 40).includes(40), `page ${p}`);
  });
  test('(\u2212) 1 page is [1]; 7 pages or fewer give every number and no gap; a current page out of range is clamped', () => {
    assert.deepEqual(PV.pageNumbers(1, 1), [1]);
    assert.deepEqual(PV.pageNumbers(1, 0), [1]);
    for (let n = 2; n <= 7; n += 1) assert.deepEqual(PV.pageNumbers(1, n), Array.from({ length: n }, (_, i) => i + 1), String(n));
    assert.deepEqual(PV.pageNumbers(99, 12), PV.pageNumbers(12, 12));
    assert.deepEqual(PV.pageNumbers(-4, 12), PV.pageNumbers(1, 12));
    assert.equal(PV.pageNumbers(5, 8).includes(0), true, '8 pages need a gap');
  });
});

describe('text of the bar, the caption and the messages (2.4, 2.12)', () => {
  test('(+) the sort: label, direction word (A\u2013Z, Z\u2013A, On first, Not set first), the caption and the live message', () => {
    assert.deepEqual([PV.sortLabel('plugin', 'name'), PV.sortLabel('plugin', 'market'), PV.sortLabel('plugin', 'state'), PV.sortLabel('skill', 'name'), PV.sortLabel('skill', 'source')], ['Plugin', 'Marketplace', 'State', 'Skill', 'Source']);
    assert.deepEqual([PV.dirWord('name', 'asc'), PV.dirWord('market', 'desc'), PV.dirWord('state', 'asc'), PV.dirWord('state', 'desc')], [`A${EN}Z`, `Z${EN}A`, 'On first', 'Not set first']);
    assert.equal(PV.sortCaption('plugin', { col: 'state', dir: 'asc' }), 'Plugins, sorted by State, On first.');
    assert.equal(PV.sortCaption('skill', { col: 'name', dir: 'desc' }), 'Skills, sorted by Skill, Z to A.');
    assert.equal(PV.sortCaption('plugin', { col: 'market', dir: 'asc' }), 'Plugins, sorted by Marketplace, A to Z.');
    assert.equal(PV.sortAnnounce('plugin', { col: 'state', dir: 'desc' }), 'Sorted by State, Not set first.');
    assert.deepEqual(PV.sortColumns('plugin').map((c) => c.col), ['name', 'market', 'state']);
    assert.deepEqual(PV.sortColumns('skill').map((c) => c.col), ['name', 'source', 'state']);
  });
  test('(\u2212) there is no Description column to sort; an unknown column reads as the name sort', () => {
    for (const kind of ['plugin', 'skill']) assert.equal(PV.sortColumns(kind).some((c) => /desc/i.test(c.col + c.label)), false);
    assert.equal(PV.sortCaption('plugin', { col: 'description', dir: 'desc' }), 'Plugins, sorted by Plugin, A to Z.');
    assert.deepEqual(PV.sortColumns('nope'), []);
  });
  test('(+) the Sort menu has one item per column and direction, in column order, with the spoken direction', () => {
    assert.deepEqual(PV.sortItems('plugin').map((i) => [i.col, i.dir, i.label]), [
      ['name', 'asc', 'Plugin, A to Z'], ['name', 'desc', 'Plugin, Z to A'], ['market', 'asc', 'Marketplace, A to Z'], ['market', 'desc', 'Marketplace, Z to A'],
      ['state', 'asc', 'State, On first'], ['state', 'desc', 'State, Not set first'],
    ]);
    assert.equal(PV.sortItems('skill').length, 6);
    assert.equal(PV.sortButtonText('plugin', { col: 'market', dir: 'asc' }), 'Sort: Marketplace, A to Z');
  });
  test('(+) the pages bar: "11\u201320 of 25", its screen-reader line, and the live message after a page or size change', () => {
    const p = PV.pageEntries(Array.from({ length: 25 }, (_, i) => i), 2, 10);
    assert.equal(PV.rangeText(p), `11${EN}20 of 25`);
    assert.equal(PV.rangeSr(p, 'plugin'), 'Showing 11 to 20 of 25');
    assert.equal(PV.rangeSr(p, 'skill'), "Showing 11 to 20 of 25, a plugin's skills count as one entry");
    assert.equal(PV.pageAnnounce(p), 'Page 2 of 3, entries 11 to 20 of 25.');
    assert.equal(PV.pageAnnounce(PV.pageEntries(Array.from({ length: 25 }, (_, i) => i), 1, 25)), 'Page 1 of 1, entries 1 to 25 of 25.');
  });
  test('(\u2212) an empty page has no range text', () => {
    const e = PV.pageEntries([], 1, 10);
    assert.deepEqual([PV.rangeText(e), PV.rangeSr(e, 'plugin'), PV.pageAnnounce(e)], ['0 of 0', 'Nothing to show', 'No entries.']);
  });
  test('(+) the pages bar shows when the whole list has more than 10 entries, also while a filter leaves one page; the filter bar with more than 8 rows', () => {
    assert.deepEqual([PV.showPages(11), PV.showPages(10), PV.showPages(0)], [true, false, false]);
    assert.deepEqual([PV.showFilter(9), PV.showFilter(8), PV.showFilter(0)], [true, false, false]);
  });
  test('(+) the filter\'s live note: "k of n plugins shown", "k of n skills shown" or none matching', () => {
    assert.equal(PV.filterNoteFor('plugin', { counts: { shown: 3, total: 25 } }), '3 of 25 plugins shown');
    assert.equal(PV.filterNoteFor('plugin', { counts: { shown: 1, total: 10 } }), '1 of 10 plugins shown');
    assert.equal(PV.filterNoteFor('skill', { counts: { shown: 2, total: 40 } }), '2 of 40 skills shown');
    assert.equal(PV.filterNoteFor('skill', { counts: { shown: 1, total: 1 } }), '1 of 1 skill shown');
    assert.equal(PV.filterNoteFor('skill', { counts: { shown: 0, total: 40 } }), 'No skill matches');
    assert.equal(PV.filterNoteFor('plugin', { counts: { shown: 0, total: 25 } }), 'No plugin matches');
  });
});

describe('the summary line (2.4)', () => {
  const line = (level, kind, v) => PV.countsLine(level, kind, v);
  test('(+) Settings plugins: installed for you, on, off and not set; project plugins: how many, set here, use Settings', () => {
    assert.equal(line('settings', 'plugin', pluginWhole()), `4 installed for you ${DOT} 2 on ${DOT} 1 off ${DOT} 2 not set`);
    assert.equal(line('project', 'plugin', pluginWhole('project')), `4 plugins ${DOT} 2 set for this project ${DOT} 2 use Settings`);
  });
  test('(+) Settings skills: yours, from plugins, set; project skills: in this project, yours, from plugins, set here', () => {
    const w = (level) => rowsView({
      level, installed: [rec(A, { user: true }), rec(B, { user: true })],
      skills: [
        { name: 'mine', sources: ['user'] }, { name: 'both', sources: ['user', 'project'] }, { name: 'ours', sources: ['project'] },
        { name: 'fmt', sources: [], plugin: B }, { name: 'zap', sources: [], plugin: B }, { name: 'lint', sources: [], plugin: A },
      ],
      states: { plugins: {}, skills: { mine: 'on', ours: 'off' } },
    });
    assert.equal(line('settings', 'skill', w('settings')), `2 yours ${DOT} 3 from 2 plugins ${DOT} 2 set`);
    assert.equal(line('project', 'skill', w('project')), `2 in this project ${DOT} 2 yours ${DOT} 3 from plugins ${DOT} 2 set for this project`);
  });
  test('(\u2212) it never depends on the filter; zero parts and no rows at all leave nothing; one reads singular', () => {
    assert.equal(line('settings', 'plugin', pluginWhole('settings', { filters: { state: 'on' } })), line('settings', 'plugin', pluginWhole()));
    assert.equal(line('settings', 'plugin', rowsView({})), '');
    assert.equal(line('settings', 'skill', rowsView({})), '');
    const one = rowsView({ level: 'project', installed: [rec(A, { user: true })] });
    assert.equal(line('project', 'plugin', one), `1 plugin ${DOT} 1 use Settings`);
    const sk = rowsView({ level: 'settings', skills: [{ name: 'q', sources: [], plugin: A }] });
    assert.equal(line('settings', 'skill', sk), '1 from 1 plugin');
  });
});

describe('rows stay in place until Update list (2.4)', () => {
  test('(+) a pick can move a row only under the State sort or with a State filter', () => {
    assert.equal(PV.movesOnPick({ col: 'state', dir: 'asc' }, {}), true);
    assert.equal(PV.movesOnPick({ col: 'name', dir: 'asc' }, { state: 'on' }), true);
    assert.equal(PV.movesOnPick({ col: 'name', dir: 'asc' }, { state: 'here' }), true);
  });
  test('(\u2212) a name, Marketplace or Source sort, a text or Source filter alone never goes stale; a forged state filter does not either', () => {
    for (const col of ['name', 'market', 'source']) assert.equal(PV.movesOnPick({ col, dir: 'desc' }, { query: 'x', source: 'missing' }), false, col);
    assert.equal(PV.movesOnPick({ col: 'name', dir: 'asc' }, { state: 'bogus' }), false);
    assert.equal(PV.movesOnPick(null, null), false);
  });
  test('(+) entryMap finds every row and group by key, filter or not; entriesByKeys keeps a saved order and drops what is gone', () => {
    const v = pluginWhole('settings', { filters: { state: 'off' } });
    const m = PV.entryMap(v, 'plugin');
    assert.deepEqual([m.size, m.get(`plugin:${A}`).row.id, m.has('plugin:nope')], [5, A, false]);
    assert.deepEqual(PV.entriesByKeys([`plugin:${C}`, `plugin:${A}`, 'plugin:gone-forever'], m).map((e) => e.row.id), [C, A]);
    assert.deepEqual(PV.entriesByKeys([], m), []);
    assert.deepEqual(PV.entriesByKeys(null, m), []);
  });
});

describe('the select options and the footnotes (2.3, 2.6)', () => {
  test('(+) the State select: All states, then the kind\'s values with their counts; at a project the groups Value and Set where', () => {
    const v = pluginList('settings');
    assert.deepEqual(PV.stateOptions('settings', 'plugin', v.options.state).map((o) => [o.value, o.label, o.group]), [
      ['', 'All states (5)', null], ['unset', 'Not set (2)', null], ['on', 'On (2)', null], ['off', 'Off (1)', null],
    ]);
    assert.deepEqual(PV.stateOptions('settings', 'skill', {}).map((o) => o.value), ['', 'unset', 'on', 'name-only', 'user-invocable-only', 'off']);
    const pj = PV.stateOptions('project', 'plugin', pluginList('project').options.state);
    assert.deepEqual(pj.map((o) => [o.value, o.group]), [['', null], ['unset', 'Value'], ['on', 'Value'], ['off', 'Value'], ['here', 'Set where'], ['inherit', 'Set where']]);
    assert.equal(pj.at(-2).label, 'Set for this project (2)');
    assert.equal(pj.at(-1).label, 'Use Settings (2)');
  });
  test('(\u2212) a plugin list never offers Name only or Slash only, Settings has no Set where, and a missing count reads 0', () => {
    for (const level of ['settings', 'project']) assert.equal(PV.stateOptions(level, 'plugin', {}).some((o) => /Name only|Slash only/.test(o.label)), false, level);
    assert.equal(PV.stateOptions('settings', 'skill', {}).some((o) => o.group !== null), false);
    assert.deepEqual(PV.stateOptions('settings', 'plugin', null).map((o) => o.label), ['All states (0)', 'Not set (0)', 'On (0)', 'Off (0)']);
  });
  test('(+) the Marketplace select lists every marketplace then Not installed; the Source select starts with This project at a project only', () => {
    const v = pluginList('settings');
    assert.deepEqual(PV.sourceOptions('settings', 'plugin', v.options.source, v.markets).map((o) => [o.value, o.label]), [
      ['', 'All marketplaces (5)'], ['market:demo-market', 'demo-market (3)'], ['market:other-market', 'other-market (1)'], ['market:team-tools', 'team-tools (1)'], ['missing', 'Not installed (1)'],
    ]);
    assert.deepEqual(PV.sourceOptions('project', 'skill', {}).map((o) => o.value), ['', 'project', 'user', 'plugin', 'readonly', 'missing']);
    assert.deepEqual(PV.sourceOptions('settings', 'skill', {}).map((o) => o.value), ['', 'user', 'plugin', 'readonly', 'missing']);
    assert.deepEqual(PV.sourceOptions('settings', 'plugin', undefined, undefined).map((o) => o.value), ['', 'missing']);
  });
  test('(+) each footnote shows once, and only while a row of that kind is on the page; the project text says Use Settings', () => {
    const rows = [{ installed: false }, { installed: false }, { found: false }, { settable: false }];
    assert.deepEqual(PV.listNotes('settings', rows, false).map((n) => n.lead), ['Not installed:', 'Not found:', "Can't be set:"]);
    assert.match(PV.listNotes('settings', rows, false)[0].text, /^nika keeps your choice so Apply can still write it\. Pick Not set and the next Apply removes it\.$/);
    assert.match(PV.listNotes('project', rows, false)[0].text, /Pick Use Settings and/);
    assert.equal(PV.listNotes('settings', [{ settable: false }], false)[0].text, PV.READ_ONLY);
    assert.deepEqual(PV.listNotes('settings', [], true).map((n) => n.text), ['Plugin skills follow their plugin, so the State filter hides them.']);
  });
  test('(\u2212) no footnote without a row of its kind; an installed plugin, a found skill and a settable one say nothing', () => {
    assert.deepEqual(PV.listNotes('settings', [{ installed: true }, { found: true, settable: true }, {}], false), []);
    assert.deepEqual(PV.listNotes('project', null, false), []);
    assert.deepEqual(PV.listNotes('project', [], undefined), []);
  });
});

// 0.6.0 (PSUX, 2b): the state switcher's words and values (design 3.1, 3.3, 5.2, 5.3, 8.7)
describe('switchValues (3.1): the values of a switcher, in order', () => {
  test('(+) Settings plugins: Not set, On, Off; project skills: Use Settings, On, Name only, Slash only, Off; every value has its icon and label', () => {
    assert.deepEqual(PV.switchValues('settings', 'plugin').map((v) => v.st), ['unset', 'on', 'off']);
    assert.deepEqual(PV.switchValues('project', 'plugin').map((v) => v.st), ['inherit', 'on', 'off']);
    assert.deepEqual(PV.switchValues('settings', 'skill').map((v) => v.st), ['unset', 'on', 'name-only', 'user-invocable-only', 'off']);
    assert.deepEqual(PV.switchValues('project', 'skill').map((v) => v.st), ['inherit', 'on', 'name-only', 'user-invocable-only', 'off']);
    assert.deepEqual(PV.switchValues('project', 'skill').map((v) => [v.icon, v.label, v.value]), [
      ['gear', 'Use Settings', null], ['check', 'On', 'on'], ['eye-off', 'Name only', 'name-only'], ['kbd', 'Slash only', 'user-invocable-only'], ['x', 'Off', 'off'],
    ]);
    assert.deepEqual(PV.switchValues('settings', 'plugin').map((v) => [v.icon, v.label, v.value]), [['m-unknown', 'Not set', null], ['check', 'On', 'on'], ['x', 'Off', 'off']]);
  });
  test('(\u2212) a plugin never gets Name only or Slash only, Settings never gets Use Settings, a project never gets Not set; a plugin skill or an unknown kind gets none', () => {
    for (const level of ['settings', 'project']) {
      const st = PV.switchValues(level, 'plugin').map((v) => v.st);
      assert.equal(st.includes('name-only') || st.includes('user-invocable-only'), false, level);
    }
    assert.equal(PV.switchValues('settings', 'skill').some((v) => v.st === 'inherit'), false);
    assert.equal(PV.switchValues('project', 'skill').some((v) => v.st === 'unset'), false);
    assert.deepEqual(PV.switchValues('settings', 'plugin-skill'), []);
    assert.deepEqual(PV.switchValues('project', 'nothing'), []);
  });
});

describe('EXPLAIN (3.3): one frozen map of every explanation, keyed by level, kind and state', () => {
  const deepFrozen = (o) => Object.isFrozen(o) && Object.values(o).every((v) => typeof v !== 'object' || v === null || deepFrozen(v));
  test('(+) there is a line for every level x kind x state the switcher offers, and the map is frozen all the way down', () => {
    assert.ok(PV.EXPLAIN && deepFrozen(PV.EXPLAIN), 'frozen');
    for (const level of ['settings', 'project']) {
      for (const kind of ['plugin', 'skill']) {
        for (const v of PV.switchValues(level, kind)) {
          const line = PV.EXPLAIN?.[level]?.[kind]?.[v.st];
          assert.ok(typeof line === 'string' && line.length > 10, `${level} ${kind} ${v.st}`);
        }
      }
    }
  });
  test('(+) the lines are the design\'s words', () => {
    const E = PV.EXPLAIN;
    assert.equal(E.settings.skill.unset, "nika writes nothing and clears what it wrote before. Claude's default applies (on).");
    assert.equal(E.settings.skill.on, 'In your / menu; Claude may also use it by itself.');
    assert.equal(E.settings.skill['name-only'], 'In your / menu; Claude sees only its name, so uses it less.');
    assert.equal(E.settings.skill.off, "Not in your / menu, and Claude can't see it.");
    assert.equal(E.settings.plugin.unset, 'nika writes nothing and clears what it wrote before. The plugin follows your own install and enable.');
    assert.equal(E.settings.plugin.on, 'Turned on in your nika projects.');
    assert.equal(E.settings.plugin.off, 'Turned off in your nika projects.');
    assert.equal(E.project.plugin.on, 'Turned on in this project.');
    assert.equal(E.project.plugin.off, 'Turned off in this project.');
    assert.equal(E.project.skill.on, E.settings.skill.on);
    assert.equal(E.project.skill.off, E.settings.skill.off);
  });
  test('(+) the Slash only line takes the row\'s menu name; Use Settings names what Settings gives, or says Not set writes nothing', () => {
    assert.equal(PV.explainLine('settings', 'skill', 'user-invocable-only', { name: 'tidy' }), 'Only when you type /tidy; Claude never uses it by itself.');
    assert.equal(PV.explainLine('project', 'skill', 'user-invocable-only', { name: 'odd-new' }), 'Only when you type /odd-new; Claude never uses it by itself.');
    assert.equal(PV.explainLine('project', 'plugin', 'inherit', { result: { st: 'on', label: 'On' } }), 'Follows Settings: now On.');
    assert.equal(PV.explainLine('project', 'skill', 'inherit', { result: { st: 'user-invocable-only', label: 'Slash only' } }), 'Follows Settings: now Slash only.');
    assert.equal(PV.explainLine('project', 'skill', 'inherit', { result: { st: 'unset', label: 'Not set' } }), 'Follows Settings: now Not set (nika writes nothing, clears what it wrote).');
    assert.equal(PV.explainLine('project', 'skill', 'inherit'), 'Follows Settings. Settings gives the value after the arrow.', 'the legend has no row, so no result');
  });
  test('(\u2212) no line names a real path, a plugin or a marketplace, and a state or kind that is not offered gives an empty line', () => {
    const all = JSON.stringify(PV.EXPLAIN);
    assert.doesNotMatch(all, /\/Users|\/home|~\/|\.claude|alpha-|demo-|[a-z0-9-]+@[a-z0-9-]+/);
    assert.equal(PV.explainLine('settings', 'plugin', 'name-only'), '');
    assert.equal(PV.explainLine('settings', 'skill', 'inherit'), '');
    assert.equal(PV.explainLine('project', 'plugin', 'user-invocable-only'), '');
    assert.equal(PV.explainLine('settings', 'plugin-skill', 'on'), '');
    assert.equal(PV.explainLine('nowhere', 'skill', 'on'), '');
  });
});

describe('the details words (5.2, 5.3): What it adds, the flags, long text, the Saved line', () => {
  test('(+) What it adds is one line of the non-zero items: counts for skills, commands and agents, words for hooks and the servers', () => {
    assert.equal(PV.addsLine({ skills: 3, commands: 2, agents: 0, hooks: true, mcpServers: true, lspServers: false }), `3 skills ${DOT} 2 commands ${DOT} hooks ${DOT} MCP servers`);
    assert.equal(PV.addsLine({ skills: 1, commands: 0, agents: 1, hooks: false, mcpServers: false, lspServers: true }), `1 skill ${DOT} 1 agent ${DOT} LSP servers`);
  });
  test('(\u2212) nothing listed says so; a count that is not a whole number above 0 and a flag that is not true are left out', () => {
    assert.equal(PV.addsLine({ skills: 0, commands: 0, agents: 0, hooks: false, mcpServers: false, lspServers: false }), 'Nothing listed.');
    assert.equal(PV.addsLine({}), 'Nothing listed.');
    assert.equal(PV.addsLine(null), 'Nothing listed.');
    assert.equal(PV.addsLine({ skills: -2, commands: 1.5, agents: '3', hooks: 'yes', mcpServers: 1 }), 'Nothing listed.');
  });
  test('(+) a skill hidden from the / menu, and one Claude cannot use by itself, each get a flag line with its icon; both can show', () => {
    assert.deepEqual(PV.skillFlags({ userInvocable: false, modelInvocable: true }), [{ icon: 'eye-off', text: 'Hidden from the / menu (user-invocable: false)' }]);
    assert.deepEqual(PV.skillFlags({ userInvocable: true, modelInvocable: false }), [{ icon: 'x', text: "Claude can't use it by itself (disable-model-invocation)" }]);
    assert.equal(PV.skillFlags({ userInvocable: false, modelInvocable: false }).length, 2);
  });
  test('(\u2212) the default shows no flag, and a row with no flags or nothing at all shows none', () => {
    assert.deepEqual(PV.skillFlags({ userInvocable: true, modelInvocable: true }), []);
    assert.deepEqual(PV.skillFlags({}), []);
    assert.deepEqual(PV.skillFlags(null), []);
  });
  test('(+) a description is long past 280 characters or 4 lines; (\u2212) a short one, and a non-string, are not', () => {
    assert.equal(PV.longText('x'.repeat(281)), true);
    assert.equal(PV.longText('a\nb\nc\nd\ne'), true);
    assert.equal(PV.longText('x'.repeat(280)), false);
    assert.equal(PV.longText('a\nb\nc\nd'), false);
    assert.equal(PV.longText(undefined), false);
    assert.equal(PV.longText(42), false);
  });
  test('(+) the Saved line: Settings names the item and its value, a project says where Apply writes it', () => {
    assert.equal(PV.savedLine('settings', 'alpha-lint', { label: 'On' }), 'Saved: alpha-lint is On.');
    assert.equal(PV.savedLine('settings', 'tidy', { label: 'Not set' }), 'Saved: tidy is Not set.');
    assert.equal(PV.savedLine('project', 'alpha-lint', { label: 'On' }), "Saved. Apply rules to write it into the project's files.");
  });
});

describe('rowsView carries the skill flags (5.3): userInvocable and modelInvocable from the listing', () => {
  test('(+) an own skill, a read-only one and a plugin skill carry both flags; a missing flag counts as the default (true)', () => {
    const v = rowsView({
      level: 'settings',
      skills: [
        { name: 'quiet', sources: ['user'], description: 'q', userInvocable: false, modelInvocable: true },
        { name: 'manual', sources: ['user'], description: 'm', userInvocable: true, modelInvocable: false },
        { name: 'plain', sources: ['user'], description: 'p' },
        { name: 'bad name', settable: false, sources: ['user'], description: 'x', userInvocable: false },
        { name: 'fmt', plugin: B, sources: [], description: 'f', userInvocable: false, modelInvocable: false },
      ],
    });
    const by = (n) => v.skills.rows.find((r) => r.name === n);
    assert.deepEqual([by('quiet').userInvocable, by('quiet').modelInvocable], [false, true]);
    assert.deepEqual([by('manual').userInvocable, by('manual').modelInvocable], [true, false]);
    assert.deepEqual([by('plain').userInvocable, by('plain').modelInvocable], [true, true]);
    assert.deepEqual([by('bad name').userInvocable, by('bad name').modelInvocable], [false, true]);
    assert.deepEqual([v.pluginSkills.rows[0].userInvocable, v.pluginSkills.rows[0].modelInvocable], [false, false]);
  });
});
