// The apply-rules sheet (public/project.js, app.css): a preview entry the server SKIPPED (a symlinked AGENTS.md beside a CLAUDE.md,
// F8) shows its own mark, label and note, is never counted as a change and never preselected. The browser is exercised by hand;
// here the real page code runs in a vm against the small fake DOM (test/fake-dom.js). Project and file names are synthetic.
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';
import { El, installDom, withClass } from './fake-dom.js';
import { h, icon } from '../public/dom.js';
import { diffEl } from '../public/save-view.js';

const PUBLIC = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const read = (f) => fs.readFileSync(path.join(PUBLIC, f), 'utf8');
const code = (src) => src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|\s)\/\/.*$/gm, '$1');
const PROJECT_SRC = code(read('project.js')).replace(/^import[\s\S]*?from '[^']+';$/gm, '').replace(/^export /gm, '');
const APP_CSS = read('app.css').replace(/\/\*[\s\S]*?\*\//g, '');
const settle = () => new Promise((r) => setImmediate(r));

let restore;
before(() => { restore = installDom(); });
after(() => restore());

const KEY = '0123456789abcdef';
const NOTE = 'AGENTS.md is a link; left as is';
const FILES = [
  { path: 'rules/orchestration.md', action: 'create', diff: '--- a/rules/orchestration.md\n+++ b/rules/orchestration.md\n@@ -0,0 +1 @@\n+# rules\n', foreign: false },
  { path: 'CLAUDE.md', action: 'update', diff: '--- a/CLAUDE.md\n+++ b/CLAUDE.md\n@@ -1 +1,3 @@\n # acme-api\n+\n+@rules/orchestration.md\n' },
  { path: 'AGENTS.md', action: 'skipped', diff: '', note: NOTE },
  { path: '.claude/settings.local.json', action: 'unchanged', diff: '', keysPreserved: true, keptKeys: 0 },
];

function rig(files, applied = { written: ['rules/orchestration.md', 'CLAUDE.md'], backupDir: '/state/backups/acme-api/20261113T000000Z' }) {
  const nodes = new Map();
  const node = (sel) => {
    if (!nodes.has(sel)) {
      const el = new El(sel === '#dlg-rules' ? 'dialog' : 'div');
      el.classList = { toggle() {} };
      nodes.set(sel, el);
    }
    return nodes.get(sel);
  };
  const calls = [];
  const copied = [];
  const appFetch = async (url, opts = {}) => {
    calls.push({ method: opts.method ?? 'GET', url, json: opts.json });
    if (url === '/api/app/rules/apply') return { status: 200, body: applied };
    if (url === '/api/app/rules/preview') return { status: 200, body: { hash: 'a'.repeat(64), files, warnings: [], backupDir: '/state/backups/acme-api/20261113T000000Z' } };
    throw new Error(`unexpected request ${url}`);
  };
  const ctx = {
    h, icon, diffEl, $: node, state: { settings: {}, projects: [], modes: { map: {} } }, hooks: {}, appFetch, announce: () => {}, copyText: (text, what) => copied.push([text, what]),
    parseModes: () => null, modesAfter: (modes) => modes, // the poll that follows an apply finds nothing new here
    errText: (r) => r?.body?.message ?? `The server answered ${r?.status}.`,
    openDialog: (dlg) => { dlg.open = true; }, swap: (host, list) => host.replaceChildren(...list.flat().filter(Boolean)),
    setBusy: () => {}, render: () => {}, rulesEl: () => new El('span'), location: { hash: '' }, document: { title: '' }, window: { addEventListener: () => {} },
    setTimeout, clearTimeout, AbortController, TextEncoder,
  };
  const api = vm.runInNewContext(`${PROJECT_SRC}\n({ openRules, ru })`, ctx);
  return { api, node, calls, ctx, copied };
}

const navButtons = (r) => r.node('#ru-main').all((n) => n.tag === 'button' && n.attrs['data-fk']?.startsWith('ruf:'));
const marks = (r) => r.node('#ru-main').all(withClass('act'));

test('(+) a skipped entry has its own mark, "skipped" label and note; it is not preselected and not counted as a change', async () => {
  const r = rig(FILES);
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  const buttons = navButtons(r);
  assert.deepEqual(buttons.map((b) => b.all(withClass('fp'))[0].textContent), FILES.map((f) => f.path));
  assert.deepEqual(buttons.map((b) => b.all(withClass('fa'))[0].textContent), ['create', 'update', 'skipped', 'unchanged']);
  const skipped = buttons[2].all(withClass('act'))[0];
  assert.equal(skipped.attrs['data-a'], 'skipped');
  assert.equal(skipped.textContent, '–', 'a mark of its own, not the "?" fallback');
  assert.equal(marks(r)[0].attrs['data-a'], 'create');
  assert.equal(r.api.ru.sel, 0, 'the first file that changes is selected, not the skipped one');
  assert.match(r.node('#ru-foot').textContent, /^2 files change · 1 unchanged · 1 skipped/);
  buttons[2].click();
  const view = r.node('#ru-main').all((n) => n.tag === 'section')[0];
  assert.match(view.textContent, /AGENTS\.md/);
  assert.ok(view.textContent.includes(NOTE), 'the note is shown');
  assert.equal(view.all(withClass('dl')).length, 0, 'no diff for a file nika does not touch');
});

const DEFAULT_UNCHANGED = 'Unchanged. Not touched.';
const viewOf = (r) => r.node('#ru-main').all((n) => n.tag === 'section')[0];
/** Opens the sheet on `files` and selects the file at `index`; returns the rig and the detail pane. */
async function pick(files, index) {
  const r = rig(files);
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  navButtons(r)[index].click();
  return { r, view: viewOf(r) };
}

test('(+) an unchanged entry with a server note shows the note in the detail pane, the list row still says "unchanged" (0.4.0)', async () => {
  const note = 'Gets the rules through @AGENTS.md.';
  const files = [FILES[0], { path: 'CLAUDE.md', action: 'unchanged', diff: '', note }];
  const { r, view } = await pick(files, 1);
  assert.ok(view.textContent.includes(note), 'the note is shown');
  assert.ok(!view.textContent.includes(DEFAULT_UNCHANGED), 'in place of the default line');
  assert.equal(view.all(withClass('d-note')).length, 1);
  assert.equal(navButtons(r)[1].all(withClass('fa'))[0].textContent, 'unchanged');
  assert.equal(view.all(withClass('dl')).length, 0, 'no diff');
});

test('(−) an unchanged entry without a note, or with one that is not a non-empty string, still says "Unchanged. Not touched."', async () => {
  for (const extra of [{}, { note: '' }, { note: 42 }, { note: { text: 'x' } }, { note: null }]) {
    const { view } = await pick([FILES[0], { path: 'CLAUDE.md', action: 'unchanged', diff: '', ...extra }], 1);
    assert.equal(view.all(withClass('d-note'))[0].textContent, DEFAULT_UNCHANGED, JSON.stringify(extra));
  }
});

test('(−) a note with markup characters shows as literal text: no element is built from it', async () => {
  const note = '<b>x</b> & <img src=x onerror=alert(1)>';
  for (const action of ['unchanged', 'skipped']) {
    const { view } = await pick([FILES[0], { path: 'CLAUDE.md', action, diff: '', note }], 1);
    const p = view.all(withClass('d-note'))[0];
    assert.equal(p.textContent, note, action);
    assert.equal(p.kids.length, 0, 'textContent only: no child nodes');
    assert.equal(view.all((n) => n.tag === 'b' || n.tag === 'img').length, 0, action);
  }
});

test('(−) a skipped entry without a note still says "Skipped. Not touched."', async () => {
  const { view } = await pick([FILES[0], { path: 'AGENTS.md', action: 'skipped', diff: '' }], 1);
  assert.equal(view.all(withClass('d-note'))[0].textContent, 'Skipped. Not touched.');
});

test('(+) with nothing else to change the skipped file is still not preselected, and the footer counts it apart', async () => {
  const r = rig([{ ...FILES[0], action: 'unchanged', diff: '' }, { ...FILES[1], action: 'unchanged', diff: '' }, FILES[2], FILES[3]]);
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  assert.equal(r.api.ru.sel, 0);
  assert.match(r.node('#ru-foot').textContent, /^0 files change · 3 unchanged · 1 skipped/);
});

test('(+) after Apply the backup path has a copy button with a title equal to its name (icon only); a failed apply shows none (0.4.0)', async () => {
  const r = rig(FILES);
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  r.node('#ru-foot').all((n) => n.attrs.id === 'ru-apply')[0].click();
  await settle();
  const copy = r.node('#ru-main').all((n) => n.tag === 'button' && n.attrs['aria-label'] === 'Copy backup path')[0];
  assert.ok(copy, 'the success view has it');
  assert.equal(copy.attrs.title, 'Copy backup path');
  copy.click();
  assert.deepEqual(r.copied, [['/state/backups/acme-api/20261113T000000Z', 'backup path']]);
  const fresh = rig(FILES);
  fresh.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  assert.equal(fresh.node('#ru-main').all((n) => n.attrs?.['aria-label'] === 'Copy backup path').length, 0, 'the preview has no such button');
});

test('(+) the page never sends a file list: apply posts the hash and the two flags only, so a skipped file cannot be written from here', () => {
  const src = code(read('project.js'));
  const apply = /json: \{ project: ru\.project\.key, hash[^}]*\}/.exec(src)?.[0] ?? '';
  assert.equal(apply, 'json: { project: ru.project.key, hash: ru.preview.hash, overwriteForeign: ru.foreignOk, gitignore: ru.gitignore }');
});

test('(+) the stylesheet gives the skipped mark its own look (dashed outline, no fill) and its own colour, apart from every other mark', () => {
  const rule = (a) => new RegExp(`\\.act\\[data-a="${a}"\\]\\s*\\{([^}]*)\\}`).exec(APP_CSS)?.[1] ?? '';
  const colour = (a) => /(?:^|;)\s*color:\s*([^;]+);/.exec(rule(a))?.[1].trim();
  assert.match(rule('skipped'), /dashed/);
  assert.match(rule('skipped'), /background:\s*none/);
  assert.ok(colour('skipped'), 'the skipped mark sets a colour');
  for (const other of ['create', 'update', 'unchanged', 'foreign']) assert.notEqual(colour('skipped'), colour(other), `not the colour of ${other}`);
});

// 0.6.0 (PS, P2AU): the apply's own warnings (the Apply record was not saved) show on the success view with the preview's warn alert
const NOT_SAVED = 'the apply record was not saved; a later Not set may not undo this Apply';
const BACKUP = '/state/backups/acme-api/20261113T000000Z';
async function appliedWith(answer, files = FILES) {
  const r = rig(files, answer);
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  r.node('#ru-main').all((n) => n.attrs.id === 'ru-fo')[0]?.fire('change', { target: { checked: true } }); // a foreign rules file needs the replace box before Apply
  r.node('#ru-foot').all((n) => n.attrs.id === 'ru-apply')[0].click();
  await settle();
  const main = r.node('#ru-main');
  return { main, warns: main.all((n) => n.attrs?.['data-kind'] === 'warn'), oks: main.all((n) => n.attrs?.['data-kind'] === 'ok') };
}

test('(+) an apply answer with warnings shows them on the success view in a warn alert, one line each as text; the success line and the backup path stay', async () => {
  const markup = '<b>x</b>';
  const { main, warns, oks } = await appliedWith({ written: ['CLAUDE.md'], backupDir: BACKUP, warnings: [NOT_SAVED, markup] });
  assert.equal(warns.length, 1);
  assert.deepEqual(warns[0].all((n) => n.tag === 'p').map((n) => n.textContent), [NOT_SAVED, markup]);
  assert.equal(warns[0].all((n) => n.tag === 'b').length, 0, 'text only: no element is built from a warning');
  assert.equal(warns[0].className, 'alert');
  assert.equal(oks.length, 1);
  assert.match(oks[0].textContent, /^Rules applied to acme-api\. 1 file written\./);
  assert.ok(main.all((n) => n.textContent === BACKUP).length > 0, 'the backup path is still shown');
});

test('(\u2212) an apply answer without warnings, or with no string among them, shows no warn alert; only the strings of a mixed list show', async () => {
  for (const extra of [{}, { warnings: [] }, { warnings: 'text' }, { warnings: [42, null, { text: 'x' }] }, { warnings: null }]) {
    const { warns, oks } = await appliedWith({ written: ['rules/orchestration.md'], backupDir: BACKUP, ...extra });
    assert.deepEqual([warns.length, oks.length], [0, 1], JSON.stringify(extra));
  }
  const { warns } = await appliedWith({ written: ['rules/orchestration.md'], backupDir: BACKUP, warnings: [7, NOT_SAVED] });
  assert.deepEqual(warns[0].all((n) => n.tag === 'p').map((n) => n.textContent), [NOT_SAVED]);
});

// 0.6.0 (LC): nika backs up only a file that was there before, so the success view names the backup folder only when a written file was
// an update in the preview
const backupParts = (main) => [
  main.all((n) => n.textContent === 'Previous versions are in the backup folder:').length,
  main.all((n) => n.attrs?.['aria-label'] === 'Copy backup path').length,
  main.textContent.includes(BACKUP),
];
const act = (path, action, more = {}) => ({ path, action, diff: '', ...more });
// a fresh project: both files are new, and the one update is the opt-in .gitignore line, which is not written unless ticked
const FRESH = [act('rules/orchestration.md', 'create'), act('CLAUDE.md', 'create'), act('.gitignore', 'update', { optional: true })];

test('(+) an apply that wrote a file that was an update shows the backup folder and its copy button, a replaced foreign file too', async () => {
  for (const [written, files] of [
    [['CLAUDE.md'], FILES],
    [['rules/orchestration.md', 'CLAUDE.md'], FILES],
    [['rules/orchestration.md'], [act('rules/orchestration.md', 'update', { foreign: true })]],
  ]) {
    const { main, oks } = await appliedWith({ written, backupDir: BACKUP }, files);
    assert.deepEqual(backupParts(main), [1, 1, true], written.join());
    assert.match(oks[0].textContent, new RegExp(`^Rules applied to acme-api\\. ${written.length} file`));
  }
});

test('(\u2212) an apply whose written files are all new shows neither the backup folder nor its copy button, whatever else the preview updates', async () => {
  for (const [written, files] of [
    [['rules/orchestration.md', 'CLAUDE.md'], FRESH],
    [['rules/orchestration.md'], FILES],
  ]) {
    const { main, oks } = await appliedWith({ written, backupDir: BACKUP }, files);
    assert.deepEqual(backupParts(main), [0, 0, false], written.join());
    assert.match(oks[0].textContent, new RegExp(`^Rules applied to acme-api\\. ${written.length} file`));
    assert.equal(main.all((n) => n.tag === 'li').length, written.length, 'the written files are still listed');
  }
});

test('(\u2212) an apply answer with no file written shows neither the backup folder nor its copy button; the "0 files written" line stays', async () => {
  for (const answer of [{ written: [], backupDir: BACKUP }, { backupDir: BACKUP }]) {
    const { main, oks } = await appliedWith(answer);
    assert.deepEqual(backupParts(main), [0, 0, false], JSON.stringify(answer));
    assert.match(oks[0].textContent, /^Rules applied to acme-api\. 0 files written\./);
    assert.equal(main.all((n) => n.tag === 'ul').length, 0, 'and no list of written files');
  }
});

// 0.6.0 (PS, P2AU): an Apply that nika refused because it could not cut its apply record shows in the existing refused phase, as text
test('(\u2212) an apply refused because the record could not be updated shows the refused alert with the server\'s text as text, no success view and only Close', async () => {
  const NOT_UPDATED = 'nika could not update its apply record, so nothing was written';
  const r = rig(FILES);
  const answer = r.ctx.appFetch;
  r.ctx.appFetch = async (url, opts) => (url === '/api/app/rules/apply' ? { status: 409, body: { error: 'refused', message: NOT_UPDATED } } : answer(url, opts));
  r.api.openRules({ key: KEY, dir: '/work/acme-api', name: 'acme-api' });
  await settle();
  r.node('#ru-foot').all((n) => n.attrs.id === 'ru-apply')[0].click();
  await settle();
  const main = r.node('#ru-main');
  const alert = main.all((n) => n.attrs?.id === 'ru-alert');
  assert.equal(alert.length, 1);
  assert.equal(alert[0].attrs['data-kind'], 'danger');
  const text = alert[0].all((n) => n.tag === 'p').map((n) => n.textContent);
  assert.equal(text.length, 1);
  assert.ok(text[0].startsWith(`nika refused to write: ${NOT_UPDATED}`), text[0]);
  assert.equal(text[0].includes('..'), false, `one period at a time: ${text[0]}`);
  assert.equal(main.all((n) => n.attrs?.['data-kind'] === 'ok').length, 0, 'no success view');
  assert.deepEqual(r.node('#ru-foot').all((n) => n.tag === 'button').map((n) => n.textContent), ['Close']);
});
