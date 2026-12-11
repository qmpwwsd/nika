// 0.6.0 (NAV): the one sidebar of the app tier, on index.html (project.js) and session.html (session.js): the project list,
// the Detected repositories, the environment, and the Full / Rail toggle with Mod+\ (design-060-nav 1, 2.8, 3.3, 3.5).
// The page hands in how it links, adds, tells and saves; this module asks the server nothing itself. Nothing runs at import.
// Every string from the server is rendered through h() (textContent). ASCII only: the session page's files are scanned for
// invisible characters.
import { h, icon } from './dom.js';
import { DETECTED_MAX, sidebarModel } from './dash-model.js';
import { wantsSideToggle, sideHint, CMD } from './shortcuts.js';

const FULL_MEDIA = '(max-width: 900px)'; // the rail stylesheet's media in the Full state: the rail only at 900 px and below
export const SAVE_FAILED = 'Could not save the sidebar setting. The sidebar is back as it was.';
export const TOO_NARROW = 'The window is too narrow for the full sidebar.';

/** One sidebar row's link: initials, name and the attention or live count (shared by the project list and the Detected list). */
export function sideLink(attrs, r) {
  return h('a', attrs,
    h('span', { class: 'mono-av', 'aria-hidden': 'true', text: r.name.split(/[-_ .]+/).filter(Boolean).map((w) => w[0]).join('').slice(0, 2).toUpperCase() || '?' }),
    h('span', { class: 'label', text: r.name }),
    r.attn ? h('span', { class: 'cnt', 'data-s': 'attn' }, h('span', { class: 'sr-only', text: ', needs you: ' }), String(r.attn))
      : r.live ? h('span', { class: 'cnt' }, h('span', { class: 'sr-only', text: ', live agents: ' }), String(r.live)) : null);
}

const plainClick = (e) => e.button === 0 && !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey;

/**
 * Wires the sidebar of the page in `doc` and returns { render, set, toggle, side }. `save(side)` and `load()` answer
 * { status, body } and may throw; `notify(msg, kind)` shows an 'error' or an 'info' message; `passthrough()` is read at each key.
 */
export function createSide({ doc = document, mac, passthrough = () => false, projectHref, detectedHref, onDetected = null, onAdd, notify, save, load }) {
  const $ = (id) => doc.getElementById(id);
  const nav = $('side');
  const tg = $('side-tg');
  const link = $('side-rail');
  const narrow = window.matchMedia?.(FULL_MEDIA) ?? null; // no matchMedia: not narrow
  // the save queue (design 3.3): `confirmed` is the server's last answer, `shown` what the page shows, `want` the one waiting value
  let confirmed = link?.media === 'all' ? 'rail' : 'full';
  let shown = confirmed;
  let want = null;
  let busy = false;
  let showAll = false; // Detected's "N more"
  let last = null; // the last render arguments, so "N more" can redraw
  let sig = '';

  /** Replace `host`'s children, keeping keyboard focus on the same control (by data-fk): a copy of app.js swap, which side.js cannot import. */
  function swap(host, nodes) {
    const fk = host.contains(doc.activeElement) ? doc.activeElement.dataset.fk : null;
    host.replaceChildren(...nodes.flat().filter(Boolean));
    if (fk) host.querySelector(`[data-fk="${CSS.escape(fk)}"]`)?.focus({ preventScroll: true });
  }

  function paint(s) {
    if (link) link.media = s === 'rail' ? 'all' : FULL_MEDIA;
    const hint = sideHint({ mac, side: s });
    tg?.setAttribute('aria-expanded', String(s === 'full'));
    if (tg) tg.title = hint.title;
    tg?.setAttribute('aria-keyshortcuts', hint.keys);
  }

  async function flush() {
    busy = true;
    while (want !== null && want !== confirmed) {
      const side = want;
      let r = null;
      try { r = await save(side); } catch { r = null; }
      if (r?.status === 200 && r.body?.ui?.sidebar === side) {
        confirmed = side; // the latest press wins: the loop sends again only if `want` moved on meanwhile
        continue;
      }
      want = null; // a failure drops the waiting value and shows the confirmed state again
      shown = confirmed;
      paint(shown);
      notify(SAVE_FAILED, 'error');
    }
    want = null;
    busy = false;
  }

  function queue(side) {
    want = side;
    if (!busy) flush();
  }

  /** Applies a stored value while no save is in flight or waiting; anything but 'full' or 'rail' is ignored. */
  function set(side) {
    if ((side !== 'full' && side !== 'rail') || busy || want !== null) return;
    confirmed = side;
    shown = side;
    paint(shown);
  }

  function toggle() {
    if (narrow?.matches) {
      notify(TOO_NARROW, 'info'); // the rail is forced at 900 px and below: nothing to toggle
      return;
    }
    shown = shown === 'rail' ? 'full' : 'rail';
    paint(shown);
    queue(shown);
  }

  /** Draws the project list, Detected, the version and the environment. `projects` is null while loading; `current` a project key or ''. */
  function render(args) {
    last = args;
    const { projects, groups, me, current } = args;
    const { empty, rows, detected, detectedMore } = sidebarModel({ projects, groups, showAll });
    // the flags before the signature: a list that has loaded empty draws nothing new, but it is no longer busy
    $('side-projects').setAttribute('aria-busy', projects ? 'false' : 'true');
    $('side-projects').hidden = empty;
    $('side-hint').hidden = !empty;
    $('side-det').hidden = !detected.length;
    const env = [me?.tmux, me?.claude, me?.version];
    const next = JSON.stringify([rows, detected, detectedMore, current, env]);
    if (next === sig) return;
    sig = next;
    // the count as the row's link is read to a screen reader, and so in its tooltip (the rail shows only the badge): ", needs you: 2", ", live agents: 1" or nothing
    const sideCount = (r) => (r.attn ? `, needs you: ${r.attn}` : r.live ? `, live agents: ${r.live}` : '');
    swap($('side-projects'), rows.map((r) => h('li', null,
      sideLink({ href: projectHref(r.key), 'data-fk': `side:${r.key}`, title: `${r.name}${sideCount(r)}`, 'aria-current': r.key === current ? 'page' : null }, r))));
    swap($('side-detected'), [
      detected.map((r) => h('li', { class: 'has-act' },
        sideLink({ href: detectedHref, 'data-fk': `det:${r.key}`, title: `Show ${r.name} on the dashboard${sideCount(r)}`, onclick: onDetected ? (e) => onDetected(r, e) : null }, r),
        h('button', { type: 'button', class: 'btn icon ghost', 'data-fk': `detadd:${r.key}`, 'aria-label': `Add ${r.name} as a project`, title: `Add ${r.name} as a project`, onclick: () => onAdd() }, icon('plus')))),
      detectedMore ? h('li', { class: 'side-more' }, h('button', {
        type: 'button', class: 'btn ghost', 'data-fk': 'det-more', 'aria-label': `Show ${detectedMore} more detected ${detectedMore === 1 ? 'repository' : 'repositories'}`, text: `${detectedMore} more`,
        onclick: () => { showAll = true; render(last); doc.querySelector(`#side-detected li:nth-child(${DETECTED_MAX + 1}) a`)?.focus(); }, // focus: the first row that was behind the button
      })) : null,
    ]);
    $('brand-ver').textContent = me?.version ? me.version.split('.').slice(0, 2).join('.') : '';
    const envWord = (name, ok) => `${name} ${ok ? 'ready' : 'missing'}`; // the rail shows only the dot: the title says which one it is
    swap($('env'), me ? [
      h('span', { class: me.tmux ? 'env-ok' : 'env-bad', title: envWord('tmux', me.tmux) }, h('span', { class: 'long', text: envWord('tmux', me.tmux) })),
      h('span', { class: me.claude ? 'env-ok' : 'env-bad', title: envWord('claude', me.claude) }, h('span', { class: 'long', text: envWord('claude', me.claude) })),
      h('span', { class: 'long', text: `nika ${me.version} \u00b7 app` }),
    ] : []);
  }

  paint(shown);
  // key hints in the sidebar follow the platform (Cmd on macOS, Ctrl elsewhere); they were app.js initControls' until 0.6.0
  for (const k of nav?.querySelectorAll('kbd[data-mod]') ?? []) k.textContent = `${mac ? CMD : 'Ctrl+'}${k.dataset.mod}`;
  for (const a of nav?.querySelectorAll('[data-nav]') ?? []) {
    a.setAttribute('aria-keyshortcuts', `${mac ? 'Meta' : 'Control'}+${a.dataset.nav === 'settings' ? ',' : '1'}`);
    // the link of the page the user is on does nothing on a plain click: no new entry, no hand-off
    a.addEventListener('click', (e) => { if (a.getAttribute('aria-current') === 'page' && plainClick(e)) e.preventDefault(); });
  }
  tg?.addEventListener('click', () => toggle());
  $('side-add')?.addEventListener('click', () => onAdd());
  doc.addEventListener('keydown', (e) => {
    if (!wantsSideToggle(e, { mac, passthrough: passthrough(), dialogOpen: Boolean(doc.querySelector('dialog[open]')) })) return;
    e.preventDefault();
    if (!e.repeat) toggle();
  });
  // a page brought back from the back/forward cache shows the state it was left in: read the stored one again
  window.addEventListener('pageshow', async (e) => {
    if (!e.persisted) return;
    let r = null;
    try { r = await load(); } catch { return; }
    if (r?.status === 200) set(r.body?.ui?.sidebar);
  });
  return { render, set, toggle, side: () => shown };
}
