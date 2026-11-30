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
