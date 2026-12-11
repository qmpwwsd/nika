// App tier only: the Settings screen, the defaults for every project. One form, one Save: PUT /api/app/settings with the whole
// editable shape (formValue). Values come from GET /api/app/settings, local rules templates from /api/app/templates (names only).
// The Save bar shows only while the form differs from the saved state. Every server string is rendered through h() (textContent).
// 0.6.0 (PS, P2a): the Plugins and Skills sections sit after the form, in the same grid beside the section index. A pick there is
// saved at once (PUT /api/app/settings/item, ps.js) and never counts as an unsaved change; a project's own choices are saved on
// its page.
// 0.6.0 (PSUX, design-060-psux 1): one page at a time, picked from the section list beside it (or, in a narrow column, from one
// "Section: <page>" menu). A switch replaces this history entry's address (#settings/<id>) and keeps its Back stamp, so one Back
// leaves Settings. The form's pages stay in the one form, only hidden, so typed edits survive a switch; the footer bar names the
// pages that hold them, and a refused Save shows the first bad field's page.
import { appFetch, applyTheme } from './api.js';
import { h, icon, capMenuHeight } from './dom.js';
import { $, $$, state, hooks, RX, toast, announce, errText, fieldError, setBusy, syncRadioCards, menuEl } from './ui.js';
import { SETTINGS_SECTIONS } from './nav.js';
import { CUSTOM, MODEL_ID, MODEL_HINT, fillModelSelect } from './models-ui.js';
import { loadSettings, loadModels } from './project.js';
import { compactPreview } from './ctx.js';
import { render } from './app.js';
import { createPanel, loadPanel } from './ps.js';

let templates = [];
let snapshot = ''; // JSON of formValue() as last populated or saved: the form has unsaved changes when it differs
let wired = false;
let psPanel = null; // 0.6.0 (PS, P2a): the Plugins and Skills sections, made on the first visit
let current = null; // 0.6.0 (PSUX): the page on screen, a listed id whose section exists
let fixPages = new Set(); // 0.6.0 (PSUX): the pages a refused Save marked "Needs a fix", while they still hold an invalid field
let menuKey = ''; // 0.6.0 (PSUX): what the narrow menu was last drawn for

const ROLES = ['orchestrator', 'reasoner', 'builder', 'scout'];
const roleSel = (r) => $(`#set-model-${r}`);
const roleCustom = (r) => $(`#set-model-${r}-custom`);

const PCT_MSG = 'Choose a whole number from 20 to 95.';

// 0.6.0 (PSUX): the page each part of the form's shape (formValue) sits on, to name the pages that hold unsaved edits
const GROUP_PAGE = { ui: 'appearance', models: 'models', compaction: 'compact', remoteControl: 'rc', permissionMode: 'perm', panePlacement: 'panes', limits: 'panes', fit: 'fit', attachments: 'attach', rules: 'tpl' };
// 0.6.0 (PSUX): a page's marker, never colour alone: its own icon, its words (for a screen reader in the list, shown in the menu)
// and its own colour (app.css .set-mark, .set-mk). Needs a fix replaces Unsaved.
const MARKS = {
  edit: { icon: 'm-edits', sr: ', unsaved changes', title: 'Unsaved changes', word: 'Unsaved', away: 'Unsaved elsewhere' },
  fix: { icon: 'warn', sr: ', needs a fix', title: 'Needs a fix', word: 'Needs a fix', away: 'Needs a fix elsewhere' },
};
const DEFAULT_COMPACT = { enabled: true, pct: 80, window: 400000 };

const form = () => $('#set-form');
const radio = (name) => $(`input[name="${name}"]:checked`, form())?.value;
const setRadio = (name, value) => {
  for (const r of $$(`input[name="${name}"]`, form())) r.checked = r.value === value;
};

function clearErrors() {
  for (const i of $$('[aria-invalid="true"]', form())) fieldError(i, '');
  compactError('');
  $('#set-sum').hidden = true;
}

// ---- Auto-compact (design 0.4 section 5) ----

/** The window select as the server stores it: a number, or 'model'. */
const compactWindow = () => {
  const v = $('#set-compact-win').value;
  return v === 'model' ? v : Number(v);
};

/** Whether the number is a whole number from 20 to 95 (blank and fractions are not). */
function compactPctOk() {
  const v = String($('#set-compact-pct').value).trim();
  const n = Number(v);
  return v !== '' && Number.isInteger(n) && n >= 20 && n <= 95;
}

/** The number's error line (its id is set-compact-err, not <input id>-err, so fieldError() does not fit). */
function compactError(msg) {
  $('#set-compact-pct').setAttribute('aria-invalid', msg ? 'true' : 'false');
  const err = $('#set-compact-err');
  err.textContent = msg;
  err.hidden = !msg;
}

/**
 * Brings the Auto-compact row in line with its three controls: Off disables the number, its stepper and the window (values kept)
 * and puts the saved number back when it was invalid; the chip shows icon, word and colour; the result line is redrawn (hidden
 * while the number is invalid); a shown error goes once the number is valid or the row is off.
 */
function syncCompact() {
  const on = $('#set-compact').checked;
  const pct = $('#set-compact-pct');
  if (!on && !compactPctOk()) pct.value = (state.settings?.compaction ?? DEFAULT_COMPACT).pct;
  if (!$('#set-compact-err').hidden && (!on || compactPctOk())) compactError('');
  pct.disabled = !on;
  $('#set-compact-win').disabled = !on;
  for (const b of $$('[data-step-for="set-compact-pct"]', form())) b.disabled = !on;
  const chip = $('#set-compact-st');
  chip.dataset.on = String(on);
  chip.replaceChildren(icon(on ? 'compact' : 'compact-off'), h('span', { text: on ? 'On' : 'Off' }));
  const line = compactPreview({ enabled: on, pct: Number(pct.value), window: compactWindow() });
  const result = $('#set-compact-result');
  result.textContent = line ?? '';
  result.hidden = line === null;
}

function renderTemplates(current) {
  const names = current && !templates.includes(current) ? [...templates, current] : templates;
  $('#set-tpl').replaceChildren(
    h('option', { value: '', text: 'Built-in template' }),
    ...names.map((n) => h('option', { value: n, text: templates.includes(n) ? `${n} (local copy)` : `${n} (not found)` })));
  $('#set-tpl').value = current ?? '';
}

/** Each role is a select (catalog, then Custom ID); a saved value outside the catalog opens as Custom ID with its field filled. */
function fillRoles(models) {
  for (const r of ROLES) {
    const value = models?.[r] ?? '';
    const custom = fillModelSelect(roleSel(r), state.models, value);
    roleCustom(r).value = custom ? value : '';
    roleCustom(r).hidden = !custom;
  }
}

function roleValue(r) {
  return roleSel(r).value === CUSTOM ? roleCustom(r).value.trim() : roleSel(r).value;
}

/** The editable shape, exactly what Save sends. */
function formValue() {
  return {
    models: Object.fromEntries(ROLES.map((role) => [role, roleValue(role)])),
    remoteControl: { enabled: $('#set-rc').checked, prefix: $('#set-rc-prefix').value.trim() },
    permissionMode: radio('perm'),
    panePlacement: radio('place'),
    fit: { mode: radio('fit') }, // 0.5.4 P2: how a session window fits Claude's pane (auto, fill, terminal, off)
    limits: { maxAgents: Number($('#set-max').value) },
    attachments: { keepDays: Number($('#set-keep-days').value) },
    rules: { localTemplate: $('#set-tpl').value || null },
    ui: { theme: radio('theme'), singleKeyShortcuts: $('#set-singlekey').checked },
    compaction: { enabled: $('#set-compact').checked, pct: Number($('#set-compact-pct').value), window: compactWindow() },
  };
}

/** The Save bar is shown exactly while the form differs from the saved state (a change that is changed back hides it again). */
function syncBar() {
  const bar = $('#set-bar');
  const was = bar.hidden;
  bar.hidden = JSON.stringify(formValue()) === snapshot;
  if (was && !bar.hidden) announce('Unsaved changes. Save or discard them at the bottom.');
  syncMarks();
}

// ---- 0.6.0 (PSUX): the pages ----

/** The section of a listed page, else null: an id passes the list before it names an element, so no other string becomes one. */
const pageEl = (id) => (SETTINGS_SECTIONS.includes(id) ? document.getElementById(`s-${id}`) : null);
const pageLinks = () => $$('.set-index a[data-sec]');
/** A page's name as the section list shows it (the link's first child; markers come after it). */
const labelOf = (id) => pageLinks().find((a) => a.dataset.sec === id)?.firstElementChild?.textContent ?? '';
/** The page a field sits on, found by its element, never by a string. */
const pageOf = (field) => SETTINGS_SECTIONS.find((id) => pageEl(id) === field.closest('.set-sec')) ?? null;

/** The pages whose part of the form differs from the saved state, in page order. */
function dirtyPages() {
  if ($('#set-bar').hidden || !snapshot) return [];
  const now = formValue();
  const was = JSON.parse(snapshot);
  const groups = Object.keys(GROUP_PAGE).filter((g) => JSON.stringify(now[g]) !== JSON.stringify(was[g]));
  return SETTINGS_SECTIONS.filter((id) => groups.some((g) => GROUP_PAGE[g] === id));
}

/** Each page's marker now: 'fix', 'edit' or null. A page leaves "Needs a fix" once it holds no invalid field. */
function pageMarks() {
  const dirty = dirtyPages();
  for (const id of [...fixPages]) if (!$('[aria-invalid="true"]', pageEl(id))) fixPages.delete(id);
  return Object.fromEntries(SETTINGS_SECTIONS.map((id) => [id, fixPages.has(id) ? 'fix' : dirty.includes(id) ? 'edit' : null]));
}

/** A marker's icon in its own colour (data-k), for the list. */
function markIcon(kind) {
  const ic = icon(MARKS[kind].icon, 'ic set-mark');
  if (kind === 'fix') ic.setAttribute('data-k', 'err');
  return ic;
}

/** A marker with its visible words, for the menu: its icon, then the words (after ", " for a screen reader in an item). */
const markWords = (kind, words, sep) => h('span', { class: 'set-mk', 'data-k': kind === 'fix' ? 'err' : 'edit' },
  sep ? h('span', { class: 'sr-only', text: ', ' }) : null, icon(MARKS[kind].icon), h('span', { text: words }));

/**
 * The list's markers, the footer bar's page names and the narrow menu, from the form as it is now.
 * 0.6.0 (PSUX): a marker, and the bar's names, are drawn again only when they change, and a list link keeps its label: only the
 * marker after it is swapped. Leaving an edited field runs this between a press's mousedown and its click, and an element removed
 * or put back in between gets no click.
 */
function syncMarks() {
  const marks = pageMarks();
  for (const a of pageLinks()) {
    const kind = marks[a.dataset.sec];
    if ((a.dataset.mark ?? '') === (kind ?? '')) continue;
    a.dataset.mark = kind ?? '';
    for (const n of [...a.childNodes].slice(1)) n.remove(); // the label stays in place, so a press on it still clicks
    if (kind) a.append(h('span', { class: 'sr-only', text: MARKS[kind].sr }), markIcon(kind));
    if (kind) a.setAttribute('title', MARKS[kind].title);
    else a.removeAttribute('title');
  }
  drawWhere(dirtyPages());
  drawMenu(marks);
}

/** The footer bar's words: the first two pages with unsaved edits as buttons, then how many more. */
function drawWhere(pages) {
  const where = $('#set-where');
  if ((where.dataset.pages ?? '') === pages.join(' ')) return;
  where.dataset.pages = pages.join(' ');
  const name = (id) => h('button', { type: 'button', class: 'btn link', text: labelOf(id), onclick: () => switchTo(id) });
  const words = [];
  pages.slice(0, pages.length > 2 ? 2 : pages.length).forEach((id, i) => words.push(...(i ? [pages.length === 2 ? ' and ' : ', '] : []), name(id)));
  if (pages.length > 2) words.push(` and ${pages.length - 2} more`);
  where.replaceChildren(...(pages.length ? ['Unsaved changes in ', ...words] : []));
}

/**
 * The narrow column's menu (owner 2026-12-01): "Section: <page>", the groups as labels, one item per page with its marker. It is
 * drawn again on every switch, so a pick leaves no open menu behind to take the focus back from the page's h2.
 * 0.6.0 (PSUX): without a switch, while the button would read the same, the button stays and only the items are replaced. Leaving
 * an edited field runs this between a press's mousedown and its click, and a button removed in between gets no click.
 */
function drawMenu(marks, force = false) {
  const host = $('#set-secmenu');
  const key = JSON.stringify([current, marks]);
  if (!host || !current || (!force && key === menuKey)) return;
  menuKey = key;
  const others = SETTINGS_SECTIONS.filter((id) => id !== current && marks[id]);
  const away = others.some((id) => marks[id] === 'fix') ? 'fix' : others.length ? 'edit' : null;
  const words = `Section: ${labelOf(current)}`;
  const items = [];
  for (const ul of $$('.set-index ul')) {
    const head = ul.getAttribute('aria-labelledby');
    if (head) items.push({ heading: document.getElementById(head)?.textContent ?? '' });
    for (const a of $$('a[data-sec]', ul)) {
      const id = a.dataset.sec;
      const kind = marks[id];
      items.push({ text: labelOf(id), fk: `secmenu:${id}`, current: id === current, run: () => switchTo(id), content: [h('span', { text: labelOf(id) }), kind ? markWords(kind, MARKS[kind].word, true) : null] });
    }
  }
  const fresh = menuEl(away ? `${words}, ${MARKS[away].away}` : words, items, 'set-secmenu', [h('span', { text: words }), away ? markWords(away, MARKS[away].away) : null, icon('chev')]);
  const btnKey = JSON.stringify([current, away]); // all the button's words come from these two
  const old = host.firstElementChild;
  if (!force && old && host.dataset.btn === btnKey) {
    const menu = $('.menu', old);
    // 0.6.0 (LC): a check that waited for a press runs after the menu has opened and focused an item, and removing that item
    // would drop the focus: the item that takes its place gets it back, with no scroll. With the focus elsewhere nothing moves.
    const fk = $$('[data-fk]', menu).find((n) => n === document.activeElement)?.dataset.fk;
    // 0.6.0 (LC): in WebKit replaceChildren puts an open, scrolled menu back to its top, so its offset is kept
    const top = menu.scrollTop;
    menu.replaceChildren(...$('.menu', fresh).children);
    menu.scrollTop = top;
    if (fk) $(`[data-fk="${fk}"]`, menu)?.focus({ preventScroll: true });
    return;
  }
  host.dataset.btn = btnKey;
  host.replaceChildren(fresh);
}

/**
 * 0.6.0 (LC): the least room, px, in which the Section menu scrolls inside itself. In Chrome it then shows one row whole and
 * part of the next, the cap including the menu's 5 px padding at each edge. With less it stays as tall as its list.
 */
const MENU_ROOM = 60;

/**
 * 0.6.0 (LC): the open Section menu is no taller than what is left of the scroll area under its button, and scrolls inside
 * (app.css), so a short area cuts none of it off. ui.js opens and places a menu from a click listener on the document, which
 * runs after this one on the menu's host, so it places the capped menu.
 */
function capMenu() {
  const btn = $('#set-secmenu [data-menu-btn]');
  if (!btn) return;
  const room = Math.floor($('#set-scroll').getBoundingClientRect().bottom - btn.getBoundingClientRect().bottom - 16);
  capMenuHeight($('#set-secmenu .menu'), room >= MENU_ROOM ? room : null);
}

/** Shows one page (an unlisted or missing one is Appearance): the list marks it current, the title names it. */
function show(id) {
  current = pageEl(id) ? id : 'appearance';
  for (const sec of SETTINGS_SECTIONS) {
    const el = pageEl(sec);
    if (el) el.hidden = sec !== current;
  }
  for (const a of pageLinks()) {
    if (a.dataset.sec === current) a.setAttribute('aria-current', 'page');
    else a.removeAttribute('aria-current');
  }
  document.title = `${labelOf(current)} \u00b7 Settings \u00b7 nika`;
  drawMenu(pageMarks(), true);
}

/** A switch inside Settings: this entry's address is replaced (its Back stamp kept; no hashchange, no new entry), then the page shows. */
function switchTo(id, { focus = true } = {}) {
  if (!pageEl(id)) return;
  try {
    history.replaceState(history.state, '', `#settings/${id}`);
  } catch {
    // WebKit limits how often an address may be replaced; the page still switches
  }
  show(id);
  $('#set-scroll').scrollTop = 0;
  if (!focus) return;
  const head = $('h2', pageEl(id));
  head.tabIndex = -1;
  head.focus({ preventScroll: true });
}

function populate() {
  const s = state.settings;
  if (!s) return;
  setRadio('theme', s.ui?.theme ?? 'system');
  $('#set-singlekey').checked = s.ui?.singleKeyShortcuts !== false;
  fillRoles(s.models);
  $('#set-rc').checked = Boolean(s.remoteControl?.enabled);
  $('#set-rc-prefix').value = s.remoteControl?.prefix ?? '';
  $('#set-rc-prefix').disabled = !$('#set-rc').checked;
  setRadio('perm', s.permissionMode);
  setRadio('place', s.panePlacement);
  setRadio('fit', s.fit?.mode ?? 'auto'); // 0.5.4 P2: an older server sends no fit group: that is Auto
  $('#set-max').value = s.limits?.maxAgents ?? 3;
  $('#set-keep-days').value = s.attachments?.keepDays ?? 7;
  renderTemplates(s.rules?.localTemplate ?? null);
  const c = s.compaction ?? DEFAULT_COMPACT;
  $('#set-compact').checked = c.enabled !== false;
  $('#set-compact-pct').value = c.pct;
  $('#set-compact-win').value = String(c.window);
  syncRadioCards(form());
  clearErrors();
  syncCompact();
  snapshot = JSON.stringify(formValue());
  $('#set-bar').hidden = true;
  fixPages.clear();
  syncMarks();
}

/**
 * Fields that fail their format check, each with its message shown. They are checked in the order of the page (Models, Auto-compact,
 * Remote Control's name prefix, Panes and limits, Attachments), so `bad[0]`, the field Save focuses, is the first bad one a reader
 * meets going down the form. test/compact-ui.test.js pins this order against index.html.
 */
function validate() {
  const bad = [];
  for (const r of ROLES) {
    const input = roleCustom(r);
    const invalid = !input.hidden && !MODEL_ID.test(input.value.trim());
    fieldError(input, invalid ? MODEL_HINT : '');
    if (invalid) bad.push(input);
  }
  const okPct = !$('#set-compact').checked || compactPctOk();
  compactError(okPct ? '' : PCT_MSG);
  if (!okPct) bad.push($('#set-compact-pct'));
  for (const input of $$('[data-rx]', form())) { // the Name prefix
    if (input.disabled) continue;
    const [re, msg] = RX[input.dataset.rx];
    const ok = re.test(input.value.trim()) && (input.dataset.rx === 'prefix' || input.value.trim() !== '');
    fieldError(input, ok ? '' : msg);
    if (!ok) bad.push(input);
  }
  const max = $('#set-max');
  const n = Number(max.value);
  const okMax = max.value.trim() !== '' && Number.isInteger(n) && n >= 1 && n <= 8;
  fieldError(max, okMax ? '' : 'Choose a whole number from 1 to 8.');
  if (!okMax) bad.push(max);
  const keep = $('#set-keep-days');
  const k = Number(keep.value); // blank is 0, so the range check refuses it
  const okKeep = Number.isInteger(k) && k >= 1 && k <= 30;
  fieldError(keep, okKeep ? '' : 'Choose a whole number from 1 to 30.');
  if (!okKeep) bad.push(keep);
  return bad;
}

function summary(text) {
  $('#set-sum-text').textContent = text;
  $('#set-sum').hidden = !text;
}

async function save(e) {
  e.preventDefault();
  if ($('#set-bar').hidden) return; // nothing changed: Enter and Mod+Enter send nothing
  const bad = validate();
  if (bad.length) {
    // 0.6.0 (PSUX): each page that holds a bad field is marked; the first one in page order is shown, with its field focused
    const pages = SETTINGS_SECTIONS.map((id) => [id, bad.filter((f) => pageOf(f) === id).length]).filter(([, n]) => n);
    const n = bad.length;
    summary(pages.length > 1 ? `${n} fields need a fix before saving: ${pages.map(([id, k]) => `${k} on ${labelOf(id)}`).join(', ')}.`
      : pages.length ? `${n} field${n === 1 ? ' needs' : 's need'} a fix before saving, on the ${labelOf(pages[0][0])} page.`
        : `${n} field${n === 1 ? ' needs' : 's need'} a fix before saving.`);
    fixPages = new Set(pages.map(([id]) => id));
    if (pages.length) switchTo(pages[0][0], { focus: false });
    syncMarks();
    bad[0].focus();
    return;
  }
  summary('');
  const btn = $('#set-save');
  setBusy(btn, true, 'Saving…');
  $('#set-discard').disabled = true;
  let r = null;
  try {
    r = await appFetch('/api/app/settings', { method: 'PUT', json: formValue() });
  } catch {
    // handled below as "could not reach"
  }
  setBusy(btn, false);
  $('#set-discard').disabled = false;
  if (r?.status === 200) {
    state.settings = r.body;
    applyTheme(r.body.ui?.theme);
    populate();
    render(true);
    toast('Settings saved');
    $('#set-h').focus();
    return;
  }
  summary(r ? errText(r) : 'Could not reach the nika server.');
  $('#set-sum').focus();
}

// 0.6.0 (LC): a press that takes the focus makes the browser fire change and blur between its mousedown and its mouseup. A blur
// check shows or removes an error line, which moves or replaces what is under the pointer, and the press is then lost. So while a
// press is held the checks wait, and they run after its click.
let held = false;
const waiting = [];
const onLeave = (check) => { if (held) waiting.push(check); else check(); };

/** 0.6.0 (LC): the press is over: its mouseup, or what comes in its place (a drag, a context menu); a key too, so a lost mouseup is not kept. */
function pressOver() {
  held = false;
  if (waiting.length) setTimeout(() => { if (!held) for (const check of waiting.splice(0)) check(); }, 0); // 0.6.0 (LC): after the click
}

function wire() {
  wired = true;
  document.addEventListener('mousedown', () => { held = true; }, true);
  for (const type of ['mouseup', 'dragend', 'contextmenu', 'keydown']) document.addEventListener(type, pressOver, true);
  $('#set-secmenu').addEventListener('click', capMenu);
  const f = form();
  f.addEventListener('input', () => {
    syncCompact();
    syncBar();
  });
  f.addEventListener('change', () => {
    syncRadioCards(f);
    $('#set-rc-prefix').disabled = !$('#set-rc').checked;
    syncCompact();
    syncBar();
  });
  $('#set-compact-pct').addEventListener('blur', () => onLeave(() => {
    compactError($('#set-compact').checked && !compactPctOk() ? PCT_MSG : '');
    syncMarks(); // 0.6.0 (PSUX): a field that is valid again takes its page out of "Needs a fix"
  }));
  f.addEventListener('submit', save);
  $('#set-discard').addEventListener('click', () => {
    populate();
    $('#set-h').focus(); // the button that held focus is hidden now
    announce('Changes discarded.');
  });
  for (const r of ROLES) {
    roleSel(r).addEventListener('change', () => { // Custom ID shows its field; any other choice hides it and drops its error
      roleCustom(r).hidden = roleSel(r).value !== CUSTOM;
      fieldError(roleCustom(r), '');
    });
    roleCustom(r).addEventListener('blur', () => onLeave(() => {
      if (!roleCustom(r).hidden) fieldError(roleCustom(r), MODEL_ID.test(roleCustom(r).value.trim()) ? '' : MODEL_HINT);
      syncMarks();
    }));
  }
  for (const input of $$('[data-rx]', f)) {
    input.addEventListener('blur', () => {
      if (input.disabled) return; // 0.6.0 (LC): asked now: the press that took the focus may disable the field before its check runs
      onLeave(() => {
        const [re, msg] = RX[input.dataset.rx];
        fieldError(input, re.test(input.value.trim()) && (input.dataset.rx === 'prefix' || input.value.trim() !== '') ? '' : msg);
        syncMarks();
      });
    });
  }
  for (const b of $$('[data-step]', f)) {
    b.addEventListener('click', () => { // data-step-for names the number (default set-max); its own min and max are the clamp
      const i = $(`#${b.getAttribute('data-step-for') || 'set-max'}`);
      const lo = Number(i.min);
      i.value = Math.min(Number(i.max), Math.max(lo, (Math.round(Number(i.value)) || lo) + Number(b.dataset.step)));
      i.dispatchEvent(new Event('input', { bubbles: true }));
    });
  }
  for (const a of pageLinks()) { // 0.6.0 (PSUX): a plain click switches the page; a middle or modifier click is the browser's
    a.addEventListener('click', (e) => {
      if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
      e.preventDefault();
      switchTo(a.dataset.sec);
    });
  }
}

/** Arrival at Settings (route()): the page the address names is shown at once, before anything loads. */
hooks.enterSettings = async (sec) => {
  if (!wired) wire();
  show(sec);
  if (!state.settings) await loadSettings().catch(() => null);
  if (!state.models) await loadModels().catch(() => null); // the first load may have failed; without a catalog only Custom ID is offered
  if (!state.settings) {
    summary('Settings could not be loaded. Check that nika is still running, then open Settings again.');
    return;
  }
  const tp = await appFetch('/api/app/templates').catch(() => null);
  templates = tp?.status === 200 ? tp.body.templates ?? [] : [];
  if ($('#set-bar').hidden) populate();
  else renderTemplates($('#set-tpl').value || null); // unsaved edits stay; only the list of templates is refreshed
  psPanel ??= createPanel({
    level: 'settings', hosts: { plugins: $('#ps-set-plugins'), skills: $('#ps-set-skills') }, sub: 'h3',
    onSaved: (body) => { if (state.settings) state.settings.defaults = { plugins: body.plugins, skills: body.skills }; },
  });
  loadPanel(psPanel, { states: state.settings.defaults }); // not awaited: the form is ready first
};

// 0.6.0 (PSUX): "Change in Settings" (shortcuts.js) while Settings is on screen: a switch, not a second Settings entry
hooks.showSettingsSection = (id) => switchTo(id);
