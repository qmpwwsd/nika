// /api/app/*: the privileged routes of the app tier (contract §2, §3, §9). The security boundary of the desktop app:
// every request passes the guard (secret, Origin, Sec-Fetch-Site, Content-Type, body cap) before any route runs. The
// router only validates, picks the module and sends its { status, body } result; the modules do the work.
// Nothing here takes a file path from a request: ids are checked against ids.js shapes, projects are looked up by key.
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import path from 'node:path';
import { send, json, readBody } from './server.js';
import { loadConfig, removeProject, updateSettings, getProjectConfig, updateProjectConfig, getOrchestrator, setOrchestrator, TEMPLATE_NAME, setItemState, effectivePlugins, effectiveSkills } from './store.js';
import { openRegular, isRealDir } from './fsafe.js';
import { configDir, stateDir } from './paths.js';
import { clean } from './text.js';
import { UUID, SUBAGENT_ID, PANE_ID, PROJECT_KEY, CLAUDE_COMMAND, COMMAND_NAME, IMAGE_REF, segment, PLUGIN_NAME, SKILL_NAME, PLUGIN_STATES, SKILL_STATES } from './ids.js';
import { listInstalled } from './collect/plugins.js';
import { listSkills, skillDetails, parseFrontmatter } from './collect/commands.js';
import { pluginInfo } from './plugin-info.js';
import { pluginsOn } from './rules.js';
import { fail, toResult, checkProject, readTarget, checkEditText, eolOf, withEol, EDIT_REFUSED, planSave, publicFiles, withProjectLock, applySave } from './project-save.js';
import { hiddenRoutes } from './hidden-routes.js';
import { readImage } from './collect/history.js';
import { IMAGE_MEDIA } from './image.js';
import { mapLimit } from './util.js';
import { MODE_TARGETS, bypassWindow, modeFromRows, promptFromRows, promptTopRow, surveyOrFollowUpShown } from './mode.js';
import { MODEL_CATALOG } from './models.js';
import { matches as etagMatches } from './mirror.js';
import { createSessionControl, promptSig, insertShown, editMode, readDraft, checkDraftBody, checkSubmitBody, checkSuggestionBody, checkDialogBody, checkSurveyBody } from './session-control.js';
import { dialogCapture, dialogOnScreen } from './dialog.js';
import { surveyOf } from './survey.js';
import { badSend } from './keys.js';
import { tagPane, pickState, claudePane, inProject } from './orchestrate.js';
import { createFit, checkFitBody, FIT_RATE } from './fit.js';
import { createScroll, checkScrollBody } from './scroll.js';
import { ID, UPLOAD_CAP, MAX_BYTES, PER_MESSAGE, checkUploadBody, KEPT_CAP, checkKeptBody, keptTextOk } from './attachments.js';
import { createAttachSend, checkAttachBody, logLine } from './attach-send.js';
import { createAutoCompact } from './autocompact.js';
import { SIG } from './draft.js';

const ELIGIBILITY_TTL_MS = 1000; // pane list + live-agent snapshot, so a 4 Hz capture does not run collect() 4 times a second
const TEMPLATES_MAX = 50;
const MODES_AT_ONCE = 4; // captures in flight for GET /modes
const RATE_WINDOW_MS = 1000; // the window of the per-pane rate limits: the fit routes (FIT_RATE requests) and the kept-text save (KEPT_RATE)
const KEPT_RATE = 8; // kept-text saves (PUT .../kept-draft) per pane per second (0.5.4, LT): the page saves at most every 500 ms, so 8 leaves room for a leave, a return and a retry
const COMMAND_MAX = 200; // characters of a slash command typed into Claude
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/; // C0, DEL, C1
const WINDOW_ACTIONS = ['quit', 'close', 'minimize', 'zoom-in', 'zoom-out', 'zoom-reset']; // what the shell can do to its window (contract §3, §5)
const CAP = { small: 4 * 1024, submit: 1024, settings: 16 * 1024, keys: 20 * 1024, spawn: 80 * 1024 };
// What can answer a permission prompt: Enter confirms the highlighted option, a digit picks an option, a paste may hold either,
// and Shift-Tab (BTab) can pick "allow for this session".
const answersPrompt = (b) => (Array.isArray(b.keys) && (b.keys.includes('Enter') || b.keys.includes('BTab'))) || (typeof b.text === 'string' && /[0-9]/.test(b.text)) || (b.paste !== undefined && b.paste !== null);
const isPlain = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const IMAGE_TYPE_NAMES = Object.values(IMAGE_MEDIA); // png, jpeg, gif, webp: the types an image route may answer with
const ATTACH_TYPE_NAMES = new Set([...IMAGE_TYPE_NAMES, 'pdf', 'text']); // the six types the store gives a file
const LABEL_MAX = 255; // a chip label (the last part of the file name, through clean())

/** The answer of GET .../kept-draft, rebuilt from whatever the store gave (0.5.4, LT): { kept: { text, shell } } only for a plain object with a keepable text and a boolean `shell`, else { kept: null }. */
function keptAnswer(given) {
  return { kept: isPlain(given) && keptTextOk(given.text) && typeof given.shell === 'boolean' ? { text: given.text, shell: given.shell } : null };
}

/** The answer of GET .../attachments, rebuilt from whatever the store gave (0.5.4, AT): exactly { files: [{ id, name, type, size }], gone: [name] }, at most PER_MESSAGE of each. */
function trayAnswer(given) {
  const out = { files: [], gone: [] };
  if (!isPlain(given)) return out;
  if (Array.isArray(given.files)) {
    for (const f of given.files) {
      if (out.files.length >= PER_MESSAGE) break;
      if (isPlain(f) && typeof f.id === 'string' && ID.test(f.id) && ATTACH_TYPE_NAMES.has(f.type) && Number.isInteger(f.size) && f.size >= 1 && f.size <= MAX_BYTES
        && typeof f.name === 'string' && f.name.length <= LABEL_MAX) out.files.push({ id: f.id, name: f.name, type: f.type, size: f.size });
    }
  }
  if (Array.isArray(given.gone)) {
    for (const name of given.gone) {
      if (out.gone.length >= PER_MESSAGE) break;
      if (typeof name === 'string' && name.length <= LABEL_MAX) out.gone.push(name);
    }
  }
  return out;
}
const err = (status, error, message) => ({ status, body: { error, message } });
/** An error answer with a `code` (0.6.0, PS, P2a): { error, code, message }. */
const errc = (status, error, message, code) => ({ status, body: { error, code, message } });
// 0.6.0 (PS, P2a): plugin and skill states, their listings, plugin.json, and the SKILL.md editor (edit only in P2a)
const ITEM_KEYS = ['kind', 'name', 'state'];
const ITEM_NAMES = { plugin: PLUGIN_NAME, skill: SKILL_NAME };
const ITEM_STATES = { plugin: PLUGIN_STATES, skill: SKILL_STATES };
const SKILL_EDIT_KEYS = ['op', 'name', 'text'];
const SKILL_MAX = 65536; // bytes of a SKILL.md the editor reads and saves
const SKILL_CAP = 2 * 64 * 1024 + 4 * 1024; // body of a SKILL.md preview or apply: JSON's escapes at most double the 64 KB text
const HASH = /^[0-9a-f]{64}$/;
const sameKeys = (body, keys) => Object.keys(body).length === keys.length && keys.every((k) => Object.hasOwn(body, k));
const skillPath = (folder) => `.claude/skills/${folder}/SKILL.md`; // the folder comes from nika's own listing (skillDetails), never from a request
/**
 * 0.6.0 (PS, P2AF): a user or project row a request may name: its `name` is its folder, the key. A read-only row (a folder that fails
 * SKILL_NAME, its name clean()ed) never answers for a name, even when clean() made that name plain; a plugin skill row has no sources.
 */
const keyRow = (r) => r.sources.length > 0 && r.settable !== false;
/** A path the skill routes send: the relative file path, from a plain folder (0.6.0, PS, P2a). */
const sentPath = (p) => clean(p, 300) ?? '';
const effectiveOf = (config, key) => ({ plugins: effectivePlugins(config, key), skills: effectiveSkills(config, key) });
/** Why nika cannot keep a SKILL.md as it is (mixed line ends, a character cleanBlock() would remove), else null. */
const skillTextReason = (text) => (eolOf(text) === 'mixed' ? 'EEOL' : EDIT_REFUSED.test(text) ? 'ECONTROL' : null);
/**
 * A skill route's error answer: a file refusal says what, never where (fwrite's and fsafe's own messages name the path; `own`: the
 * refusal is nika's own fixed text; a text with no path in it, such as SF's own, is kept), and no backup folder.
 */
function skillAnswer(r, own) {
  if (r.body.error === 'refused' && !own && (typeof r.body.message !== 'string' || /[\\/]/.test(r.body.message))) r.body.message = `nika cannot safely use this file (${r.body.code})`;
  delete r.body.backupDir;
  return r;
}
const skillResult = (e) => skillAnswer(toResult(e), Boolean(e.status));
// App copy (ADR 0011): fixed codes and texts only, never a path or OS error text (the module's errors carry just a code)
const COPY_ERRORS = {
  unsupported: [409, 'the app copy is for macOS'],
  'no-source': [409, 'nika cannot find its own app to copy'],
  'foreign-target': [409, "~/Applications or ~/Applications/nika.app isn't a folder nika can safely replace"],
  'copy-busy': [409, 'nika is already copying the app'],
  'copy-failed': [500, 'nika could not copy the app to Applications'],
  'dismiss-failed': [500, 'nika could not record your choice'],
};
const NO_COPY = { state: 'no-source', managed: false, dismissed: false, version: null, available: null, running: false };
const sha256 = (s) => crypto.createHash('sha256').update(s).digest();

/** `/` + a COMMAND_NAME, optionally followed by one space and arguments; at most COMMAND_MAX characters, no control characters. */
function isCommandText(text) {
  if (typeof text !== 'string' || !text.startsWith('/') || [...text].length > COMMAND_MAX || CONTROL.test(text)) return false;
  const space = text.indexOf(' ');
  return COMMAND_NAME.test(text.slice(1, space < 0 ? undefined : space));
}

/** Names (never contents) of the local rule templates in `dir`: regular files owned by the user (fsafe), sorted, at most 50. */
async function listTemplates(dir) {
  if (!(await isRealDir(dir))) return [];
  let names;
  try {
    names = (await fs.readdir(dir)).filter((n) => TEMPLATE_NAME.test(n)).sort();
  } catch {
    return [];
  }
  const out = [];
  for (const name of names) {
    if (out.length === TEMPLATES_MAX) break;
    try {
      await (await openRegular(path.join(dir, name))).handle.close();
      out.push(name);
    } catch {
      // a symlink, FIFO, hard link or foreign-owned file is not a template
    }
  }
  return out;
}

/**
 * @param {object} o
 * @param {string} o.secret  the 43-char secret received on stdin
 * @param {object} o.ctx     { env, exec, tmuxBin, claudeBin, nikaArgv, claudeDir, now, started, fit (added here: the fit controller, which spawn
 *                           and appio.js use; src/fit.js), registryReadable() → Promise<boolean> (added here: the session registry was read, which
 *                           Start asks before it reads a saved orchestrator; src/orchestrate.js), findSession(id) → { agent, group } | null
 *                           (src/model.js: one session by id whatever its age, live state included; throws EINDEX when the index is unreadable),
 *                           findSessions(ids) → Map id → { agent, group } (src/model.js: ended sessions by id, ONE transcript-index walk for
 *                           all of them, no ps and no tmux; throws EINDEX), findGroup(key) -> group | null (src/model.js: one folder by key whatever
 *                           the age of its sessions, an index-only walk; throws EINDEX; only the Remove of a folder asks it) }; handed to the modules as is
 * @param {object} o.deps    { version, collect() → snapshot, listPanes() → { panes, error }, readHistory, readSubagentHistory, listPlugins, rulesState,
 *                           preview, apply, spawnAgent, startOrchestrator, mirror, keys, picker (start/status for folders, startFiles/filesStatus for the
 *                           attachment file chooser), listCommands;
 *                           window(action), the shell relay: writes one `window` line (appio.js);
 *                           appCopy { state(), install(), dismiss() } (src/appcopy.js bound to this install);
 *                           createSessionControl, a test seam for the factory in session-control.js;
 *                           createFit, the same for the factory in fit.js;
 *                           createScroll, the same for the factory in scroll.js;
 *                           readImage, a test seam for the one in collect/history.js (the picture a history entry names; default: the real one);
 *                           attachments, the attachment store (src/attachments.js, built by appio.js: save, lookup, remove, markSent, readImage, and the pane trays of 0.5.4, AT: bindTray, hasTray, listTray, dropPanes,
 *                           and the kept text of 0.5.4, LT: keepText, readText, hasText);
 *                           createAttachSend, the same seam for the factory in attach-send.js;
 *                           createAutoCompact, the same for the sweeper of the typed /compact in autocompact.js (0.5.4, AC; built here, ticked by appio.js, exposed as ctx.autoCompact);
 *                           log(line), where the attachment lines (`nika: attachments: <code>`) go: appio's stderr, the same as the store's (default: process.stderr) }
 * @returns {(req, res, url, port) => Promise<boolean>} true when it handled the request (every /api/app/* request)
 */
export function createAppApi({ secret, ctx, deps }) {
  const secretHash = sha256(secret);
  const historyCache = {};
  let eligibility = null; // { at, promise }
  const held = new Map(); // pane id → the last mode read from its footer (shown while a prompt or dialog covers the footer)
  const vim = new Map(); // pane id → true once its mode line has shown -- INSERT -- (Claude's input is in vim mode)
  const plain = new Map(); // pane id → true once a probe `i` landed as text (Claude's input is not in vim mode); the draft route sets and drops it
  // pane id -> ctx.now() of the last request a user's action made for it (0.5.4, AC, design 2.3). The typed /compact waits QUIET_MS after it. Memory only, never on the wire.
  const touched = new Map();
  const stamp = (id) => { touched.set(id, ctx.now()); };

  const guard = (req, port) => {
    const given = req.headers['x-nika-app'];
    if (typeof given !== 'string' || !crypto.timingSafeEqual(sha256(given), secretHash)) return false;
    const origin = req.headers.origin;
    if (origin !== undefined && origin !== `http://127.0.0.1:${port}`) return false;
    const site = req.headers['sec-fetch-site'];
    return site === undefined || site === 'same-origin' || site === 'none';
  };

  // --- pane eligibility (contract §3): in the current tmux list, running claude, AND a live Claude session's pane or one nika started ---

  function loadEligibility() {
    const t = ctx.now();
    if (eligibility && t >= eligibility.at && t - eligibility.at < ELIGIBILITY_TTL_MS) return eligibility.promise;
    const promise = (async () => {
      const [{ panes, error }, snapshot] = await Promise.all([deps.listPanes(), deps.collect().catch(() => null)]);
      // pane ids restart with the tmux server: a stale `started` entry must not make a stranger's pane eligible
      if (!error) for (const id of [...ctx.started.keys()]) if (!panes.has(id)) ctx.started.delete(id);
      // pane id → registry state of its live agent; two live agents claiming one pane is ambiguous, so never idle (null)
      const live = new Map();
      for (const g of snapshot?.groups ?? []) for (const a of g.agents) if (a.live && a.pane?.id) live.set(a.pane.id, live.has(a.pane.id) ? null : (a.state ?? null));
      const e = { panes, error, live, snapshot };
      // a reused pane id starts fresh; a failed tmux list or registry read proves nothing, so one blip keeps the memory
      // (losing vim memory would let End type into a vim normal-mode input without `i` first)
      if (!error && snapshot) for (const id of [...held.keys(), ...vim.keys(), ...plain.keys()]) if (!isEligible(e, id)) { held.delete(id); vim.delete(id); plain.delete(id); }
      // a typing stamp (0.5.4, AC) goes only when a GOOD tmux listing no longer lists the pane (the id may be reused), the sweeper's forget-unlisted rule: a registry read
      // that missed a live session (a failed readdir, a session file read mid-write) must not delete it, or C6 (no user action in the last 60 s) could be skipped
      if (!error) for (const id of [...touched.keys()]) if (!panes.has(id)) touched.delete(id);
      // the unsent attachments of a pane (0.5.4, AT) go with its session: only a GOOD listing that no longer lists the pane, or lists it dead, drops its tray (a pane
      // that is listed but not eligible for a moment keeps it: deleting files is worse than keeping them). Not awaited: dropPanes never rejects
      if (!error && typeof deps.attachments?.dropPanes === 'function') deps.attachments.dropPanes((p) => { const row = panes.get(p); return !row || row.dead === true; });
      return e;
    })();
    eligibility = { at: t, promise };
    promise.catch(() => {
      if (eligibility?.promise === promise) eligibility = null;
    });
    return promise;
  }

  // the registry's `tmuxPane` is agent-writable, and tmux can reuse a pane id after a restart: a pane qualifies, through
  // the registry or because nika started it, only while it really runs claude, so neither a forged entry nor a stale id
  // can route typed text into a shell pane (a started `_run-agent` pane shows as `node`). A dead pane (tmux's remain-on-exit keeps
  // it, with its tags and a command that still reads as claude) never qualifies (0.5): nothing receives keys there, and its
  // screen is a stale picture; src/collect/tmux.js drops a row whose pane_dead is not exactly 0 or 1
  const isEligible = (e, id) => {
    const pane = e.panes.get(id);
    return Boolean(pane) && pane.dead !== true && CLAUDE_COMMAND.test(String(pane.command ?? '').trim()) && (e.live.has(id) || ctx.started.has(id));
  };

  async function eligiblePane(raw) {
    const id = segment(raw, PANE_ID);
    if (!id) return { failure: err(404, 'not_found', 'pane not found') };
    const e = await loadEligibility();
    if (isEligible(e, id)) return { id, e };
    return { failure: err(404, 'not_found', e.error ? clean(e.error, 200) : 'pane not found') };
  }

  /**
   * { mode, modeConfirmed, prompt } of a pane's screen (contract §3). A footer that reads is shown and remembered; when it
   * does not (a prompt or dialog covers it) the last remembered mode, else the mode a nika-started pane was launched with,
   * is shown with modeConfirmed false; with neither the mode is `unknown`. The prompt carries the sig the answer route checks and
   * `bypass`, the answer route's own window test, so the page hides the buttons exactly when the route would refuse them. It also carries `top` (0.5.1, E),
   * the screen row of the prompt's question: display only, the page crops the terminal view there; no route reads it back and it is in no sig.
   */
  function readScreen(id, rows) {
    const footer = modeFromRows(rows);
    if (insertShown(rows)) { vim.set(id, true); plain.delete(id); }
    if (footer !== 'unknown') held.set(id, footer);
    const mode = footer !== 'unknown' ? footer : (held.get(id) ?? ctx.started.get(id)?.mode ?? 'unknown');
    const prompt = promptFromRows(rows);
    return { mode, modeConfirmed: footer !== 'unknown' || mode === 'unknown', prompt: prompt && { ...prompt, sig: promptSig(rows), bypass: bypassWindow(rows), top: promptTopRow(rows) } };
  }

  // Registry state of a pane's live agent. `{ fresh: true }`: the caller is about to act on the answer (a second Escape, an Enter), so the 1 s snapshot is dropped first.
  const registryState = async (id, o) => {
    if (o?.fresh === true) eligibility = null;
    return (await loadEligibility()).live.get(id) ?? null;
  };

  /**
   * Whether the session registry could be read (the snapshot's `sources.registry` is 'ok'), from a fresh snapshot: Start acts on the answer.
   * Without the registry no session reads live, so a live saved orchestrator would read ended and Start would resume it in a second claude.
   * A snapshot that could not be taken, or has no `sources` at all, is not readable. startOrchestrator asks it through ctx (src/orchestrate.js).
   */
  ctx.registryReadable = async () => {
    eligibility = null;
    const e = await loadEligibility().catch(() => null);
    return e?.snapshot?.sources?.registry === 'ok';
  };

  // One controller for the whole server: its per-pane lock covers mode, answer, command and End together.
  const control = (deps.createSessionControl ?? createSessionControl)({
    mirror: deps.mirror,
    keys: deps.keys,
    // a failed listing throws: it proves nothing about the pane (null would read as "gone"). A dead pane is gone too (0.5): with remain-on-exit
    // tmux keeps it listed after /exit with its command still named claude (from the pane's argv), so only pane_dead says Claude ended
    paneCommand: async (id) => {
      const { panes, error } = await deps.listPanes();
      if (error) throw new Error(error);
      const pane = panes.get(id);
      return pane && pane.dead !== true ? String(pane.command ?? '').trim() : null;
    },
    stateOf: registryState,
    vimOf: (id) => vim.get(id) === true,
    plainOf: (id) => plain.get(id) === true,
    // what the draft route learned about a pane's edit mode: vim (INSERT seen), plain (a probe `i` landed as text) or nothing known
    setEdit: (id, kind) => {
      if (kind === 'vim') { vim.set(id, true); plain.delete(id); } else if (kind === 'plain') { plain.set(id, true); vim.delete(id); } else { vim.delete(id); plain.delete(id); }
    },
    now: () => ctx.now(),
  });

  // One fit controller for the whole server (0.5, W7, ADR 0017): every tmux change it makes runs in the controller's per-pane lock.
  // appio.js recovers and releases through it.
  const fit = (deps.createFit ?? createFit)({ exec: ctx.exec, tmuxBin: ctx.tmuxBin, now: () => ctx.now(), stateDir: stateDir(ctx.env), lock: control.withPaneLock });
  ctx.fit = fit;
  // The scroll controller (0.5, W3, ADR 0018): one lock with every other control action, and no key while a Stop/End interrupt runs (keyGap).
  const scroller = (deps.createScroll ?? createScroll)({ mirror: deps.mirror, keys: deps.keys, lock: control.withPaneLock, keyGap: control.keyGap, now: () => ctx.now() });
  const rateHits = new Map(); // `<bucket> <pane id>` -> timestamps of the requests inside the last RATE_WINDOW_MS (the fit PUT, the fit DELETE and the kept-text save each have their own bucket)

  /**
   * `max` requests per bucket and pane per second, a sliding window like src/keys.js; buckets that went quiet are forgotten on every call.
   * The fit DELETE has its own bucket: a page that closes right after a burst of heartbeats must still give its window back. The kept-text save ('KEPT', 0.5.4, LT) shares none.
   */
  function rateAllowed(bucket, pane, max) {
    const id = `${bucket} ${pane}`;
    const t = ctx.now();
    for (const [k, v] of rateHits) {
      const recent = v.filter((ts) => ts > t - RATE_WINDOW_MS);
      if (recent.length) rateHits.set(k, recent);
      else rateHits.delete(k);
    }
    const recent = rateHits.get(id) ?? [];
    if (recent.length >= max) return false;
    recent.push(t);
    rateHits.set(id, recent);
    return true;
  }

  // Attachments (0.5, W2, ADR 0016): the send runs under the controller's pane lock and keys only while no Stop/End interrupt runs (keyGap).
  const attachLog = deps.log ?? ((line) => process.stderr.write(`${line}\n`));
  const attachSend = (deps.createAttachSend ?? createAttachSend)({
    mirror: deps.mirror, keys: deps.keys, store: deps.attachments, lock: control.withPaneLock, keyGap: control.keyGap,
    vimOf: (id) => vim.get(id) === true, plainOf: (id) => plain.get(id) === true, log: attachLog,
  });

  // The sweeper of the typed /compact (0.5.4, AC, ADR 0014 amendment): appio.js ticks it every 3 s and stops it at finish. It reads the same eligibility
  // snapshot the routes use, types only through the controller's autoCompact (per-pane lock, fresh screen checks), and waits for the stamps above.
  ctx.autoCompact = (deps.createAutoCompact ?? createAutoCompact)({
    eligibility: () => loadEligibility(),
    isEligible,
    compact: (pane) => control.autoCompact(pane),
    touchedAt: (pane) => touched.get(pane) ?? -Infinity,
    now: () => ctx.now(),
    log: attachLog,
  });

  /**
   * What a pane's attachments are filed under: `{ key, owner }`, from nika's own snapshot, never from the request. `key` is the repository key when exactly one
   * live agent claims the pane, else the key of a pane nika started; null = unknown or ambiguous (two claims), the route answers 409. `owner` (0.5.4, AT) is the
   * Claude that holds the pane, `{ pid, session }`: the claiming row's pid, and the session in the pane (`hostId ?? id`: after /compact the row is the background
   * child's, whose `hostId` is the session the pane had); null when no row claims it (a pane nika started whose entry is not written yet) or neither part is known.
   */
  async function paneClaim(id) {
    const claims = [];
    for (const g of (await loadEligibility()).snapshot?.groups ?? []) for (const a of g.agents) if (a.live && a.pane?.id === id) claims.push({ key: g.key, agent: a });
    const key = claims.length === 0 ? ctx.started.get(id)?.key : claims.length === 1 ? claims[0].key : null;
    if (typeof key !== 'string' || !PROJECT_KEY.test(key)) return { key: null, owner: null };
    const a = claims.length === 1 ? claims[0].agent : null;
    const pid = Number.isInteger(a?.pid) && a.pid > 0 ? a.pid : null;
    const session = typeof (a?.hostId ?? a?.id) === 'string' ? (a.hostId ?? a.id) : null;
    return { key, owner: pid === null && session === null ? null : { pid, session } };
  }

  // --- projects ---

  /**
   * The saved orchestrator of each of `projects` for GET /projects (contract C1): Map project key → { sessionId, state, name, pane } | null.
   * One snapshot and at most ONE transcript-index lookup for the whole request, whatever the number of projects (the page polls this every
   * 3 s): a pick the cached 24 h snapshot (shared with /modes) holds costs nothing, and a live session is always in it; the ones it
   * misses are ended or gone, and findSessions settles all of them in one walk. Each is read with pickState, the reading Start uses
   * (a session of another project reads gone, T47). null = unknown (no snapshot, the session registry could not be read, or the index could not be read): the page keeps what it had.
   */
  async function orchestrators(config, projects) {
    const picks = projects.map((p) => [p, config.perProject[p.key]?.orchestratorSessionId]).filter(([, id]) => id);
    const out = new Map();
    if (!picks.length) return out;
    const snapshot = (await loadEligibility().catch(() => null))?.snapshot;
    // without the snapshot, or with a registry that could not be read (0.5; the sessions folder is unreadable), a live session could not be told
    // from an ended one: every pick is unknown, whatever else the snapshot holds, and the index is not asked
    if (!snapshot || snapshot.sources?.registry !== 'ok') {
      for (const [p] of picks) out.set(p.key, null);
      return out;
    }
    const known = new Map();
    // a session that a background session continues (after /compact; `hostId`) has no row of its own: its pick reads as that row
    for (const group of snapshot.groups ?? []) for (const agent of group.agents) for (const id of [agent.id, agent.hostId]) if (id) known.set(id, { agent, group });
    const missing = [...new Set(picks.map(([, id]) => id).filter((id) => !known.has(id)))];
    let indexed = new Map();
    let unreadable = false;
    if (missing.length) {
      try {
        indexed = await ctx.findSessions(missing);
      } catch {
        unreadable = true;
      }
    }
    for (const [p, id] of picks) {
      const hit = known.get(id) ?? indexed.get(id) ?? null;
      // The pick is a host that a live background session of this project continues (after /compact): the host's transcript ends there and
      // the child's is the conversation, so the pick moves to the child's id (owner decision 2026-11-15; app tier only, T53). Best effort
      // and only while the saved pick is still that host id (a PUT or DELETE since this request began wins); the answer reads the child.
      const child = hit?.agent.hostId === id && hit.agent.live && inProject(hit.group, p) ? hit.agent.id : null;
      if (child) {
        try {
          // 0.6.0 (RES): the conversation is the same one, so the run stays and its child sessions can still be brought back
          if ((await getOrchestrator(p.key, ctx.env)) === id) await setOrchestrator(p.key, child, ctx.env, { keepRun: true });
        } catch {
          // nothing changes and nothing is shown; the next poll tries again
        }
      }
      out.set(p.key, !hit && unreadable ? null : pickState(p, child ?? id, hit));
    }
    return out;
  }

  async function toProject(p, orchestrator = null) {
    return { key: p.key, dir: p.dir, name: p.name, addedAt: p.addedAt ?? null, rules: await deps.rulesState(p), orchestrator };
  }

  async function projectOf(body) {
    const key = body.project;
    if (typeof key !== 'string' || !PROJECT_KEY.test(key)) return { failure: err(400, 'invalid', 'project must be a project key') };
    const project = (await loadConfig(ctx.env)).config.projects.find((p) => p.key === key);
    return project ? { project } : { failure: err(404, 'not_found', 'project is not registered') };
  }

  // --- handlers: ({ params, query, body, req }) → { status, body, headers? } ---

  const routes = [];
  const route = (method, re, cap, handler) => routes.push({ method, re, cap, handler });

  route('GET', /^\/api\/app\/me$/, 0, async () => ({
    status: 200,
    body: {
      tier: 'app',
      version: deps.version,
      platform: process.platform,
      tmux: path.isAbsolute(String(ctx.tmuxBin)), // findTmux() answers a bare "tmux" when it found none
      claude: Boolean(ctx.claudeBin),
      configDir: configDir(ctx.env),
      stateDir: stateDir(ctx.env),
      appCopy: await deps.appCopy.state().catch(() => NO_COPY), // display only: a failing check must not take the whole page down
    },
  }));

  // --- the copy of the app in ~/Applications (ADR 0011): the request names an action and nothing else, never a path ---

  route('POST', /^\/api\/app\/app-copy$/, CAP.small, async ({ body }) => {
    const keys = Object.keys(body);
    if (keys.length !== 1 || keys[0] !== 'action' || !['install', 'dismiss'].includes(body.action)) return err(400, 'invalid', 'action must be install or dismiss');
    try {
      if (body.action === 'dismiss') {
        await deps.appCopy.dismiss();
        return { status: 200, body: { dismissed: true } };
      }
      const { state, version, restart } = await deps.appCopy.install(); // the contract's three fields; `changed` is for the CLI
      return { status: 200, body: { state, version, restart } };
    } catch (e) {
      const code = body.action === 'dismiss' ? 'dismiss-failed' : Object.hasOwn(COPY_ERRORS, e?.code) && e.code !== 'dismiss-failed' ? e.code : 'copy-failed';
      return err(COPY_ERRORS[code][0], code, COPY_ERRORS[code][1]);
    }
  });

  // --- the desktop window (F2): the page asks, the shell acts; the request names an action and nothing else ---

  route('POST', /^\/api\/app\/window$/, CAP.small, async ({ body }) => {
    const keys = Object.keys(body);
    if (keys.length !== 1 || keys[0] !== 'action' || !WINDOW_ACTIONS.includes(body.action)) return err(400, 'invalid', `action must be one of ${WINDOW_ACTIONS.join(', ')}`);
    deps.window(body.action);
    return { status: 204, body: null };
  });

  route('GET', /^\/api\/app\/projects$/, 0, async () => {
    const { config } = await loadConfig(ctx.env);
    const picks = await orchestrators(config, config.projects);
    return { status: 200, body: { projects: await Promise.all(config.projects.map((p) => toProject(p, picks.get(p.key) ?? null))) } };
  });

  route('POST', /^\/api\/app\/projects\/pick$/, CAP.small, async () => {
    const reqId = deps.picker.start();
    return reqId ? { status: 202, body: { reqId } } : err(429, 'busy', 'a folder picker is already open');
  });

  route('GET', /^\/api\/app\/projects\/pick\/([^/]+)$/, 0, async ({ params }) => {
    const reqId = segment(params[0], UUID);
    const st = reqId && deps.picker.status(reqId);
    if (!st) return err(404, 'not_found', 'no such picker request');
    if (st.state !== 'done') return { status: 200, body: { state: st.state } };
    const picks = await orchestrators((await loadConfig(ctx.env)).config, [st.project]); // a folder added again may already have a pick
    return { status: 200, body: { state: 'done', project: await toProject(st.project, picks.get(st.project.key) ?? null) } };
  });

  route('DELETE', /^\/api\/app\/projects\/([^/]+)$/, CAP.small, async ({ params }) => {
    const key = segment(params[0], PROJECT_KEY);
    if (!key || !(await removeProject(key, ctx.env))) return err(404, 'not_found', 'project is not registered');
    return { status: 200, body: { removed: true } };
  });

  // --- the project's orchestrator (0.4): which session is it, saved by id; never a path, only a session nika itself indexed ---

  const adopting = new Set(); // project keys with a PUT in flight: one adoption at a time per project (M3)

  route('PUT', /^\/api\/app\/projects\/([^/]+)\/orchestrator$/, CAP.small, async ({ params, body }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    if (Object.keys(body).length !== 1 || typeof body.sessionId !== 'string' || !UUID.test(body.sessionId)) return err(400, 'invalid', 'body must be { sessionId: a session id }');
    // The checks below and the tagging read one state and act on it: two overlapping PUTs (two windows, a double click) could
    // each pass "no other orchestrator runs" and tag two panes. The second waits for nobody; it is told to try again.
    if (adopting.has(project.key)) return err(409, 'busy', "Another change to this project's orchestrator is still running. Try again.");
    adopting.add(project.key);
    try {
      return await adopt(project, body.sessionId);
    } finally {
      adopting.delete(project.key);
    }
  });

  async function adopt(project, id) {
    let found;
    try {
      found = await ctx.findSession(id);
    } catch {
      return err(503, 'index_unavailable', "nika can't read its list of sessions right now. Nothing changed.");
    }
    if (!found) return err(404, 'not_found', "nika can't find that session any more. Its transcript may have been deleted. Nothing changed.");
    const { agent, group } = found;
    // the same reading as the list and Start (pickState): another project's session is gone there, refused here
    if (pickState(project, id, found).state === 'gone') return err(409, 'other_project', "That session belongs to another project, so it can't be this project's orchestrator. Nothing changed.");
    if (agent.live && agent.role === 'agent') return err(409, 'agent_session', "That session is an agent nika started, so it can't be the orchestrator. Nothing changed.");
    if (agent.live && agent.role === 'sub-orchestrator') return err(409, 'agent_session', "That session is a sub-orchestrator nika started, so it can't be the orchestrator. Nothing changed.");
    // another main orchestrator that runs: a pane tagged orchestrator (a sub-orchestrator is tagged differently and never counts), or the saved pick while it runs
    const pick = await getOrchestrator(project.key, ctx.env);
    // a row that continues `id` (hostId, after /compact) or the pick is that session itself, not another one
    const same = (a, x) => Boolean(x) && (a.id === x || a.hostId === x); // x may be null (no pick), and so may hostId
    if (group.agents.some((a) => a.live && !same(a, id) && (a.role === 'orchestrator' || same(a, pick)))) {
      return err(409, 'orchestrator_running', "Another session is running as this project's orchestrator. End it first, then choose another. Nothing changed.");
    }
    // a live session needs a tmux pane that really runs claude: the tags go on that pane
    const pane = claudePane(agent);
    if (agent.live && !pane) return err(409, 'no_pane', "This session isn't running in tmux, so nika can't make it the orchestrator. End it, then use Resume as orchestrator.");
    try {
      await setOrchestrator(project.key, id, ctx.env);
    } catch (e) {
      if (e?.code === 'ENOENT') return err(404, 'not_found', 'project is not registered'); // removed while this request was in flight
      throw e;
    }
    if (pane) {
      await tagPane(ctx, pane.id, 'orchestrator', `${project.key}/orchestrator`, 1);
      ctx.started.set(pane.id, { key: project.key, name: 'orchestrator', sessionId: id, role: 'orchestrator' });
      eligibility = null; // the pane is eligible at once
    }
    return { status: 200, body: { orchestrator: pickState(project, id, found) } };
  }

  // forgets the id only: a live pane keeps its tags until it ends
  route('DELETE', /^\/api\/app\/projects\/([^/]+)\/orchestrator$/, CAP.small, async ({ params }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    try {
      await setOrchestrator(project.key, null, ctx.env);
    } catch (e) {
      if (e?.code === 'ENOENT') return err(404, 'not_found', 'project is not registered');
      throw e;
    }
    return { status: 200, body: { orchestrator: null } };
  });

  // --- settings and plugins ---

  const withoutProjects = ({ projects, ...settings }) => settings; // Settings = the config schema without `projects`

  route('GET', /^\/api\/app\/settings$/, 0, async () => ({ status: 200, body: withoutProjects((await loadConfig(ctx.env)).config) }));

  route('PUT', /^\/api\/app\/settings$/, CAP.settings, async ({ body }) => {
    if (body.permissionMode === 'bypassPermissions') return err(400, 'invalid', 'bypassPermissions is never allowed');
    try {
      const next = await updateSettings(body, ctx.env);
      fit.setMode(next.fit.mode); // 0.5.4 (P2): the saved Fit mode reaches the controller at once (a refused save never gets here); it never rejects
      return { status: 200, body: withoutProjects(next) };
    } catch (e) {
      if (e?.code === 'EINVAL') return err(400, 'invalid', clean(e.warnings?.[0] ?? e.message, 200) ?? 'invalid settings');
      throw e;
    }
  });

  // Per-project config (0.3.4): saved on the project page, one project at a time, so the Settings page cannot overwrite it.
  // The body is exactly one field, so the dialogs and menus never overwrite each other: { models } (0.4), { permissionMode },
  // { panePlacement } or { maxAgents } (0.4.0; a value, or null for "use Settings"). Plugins and skills (0.6.0, PS, P2a) go
  // through PUT .../item; GET adds their effective states.
  route('GET', /^\/api\/app\/projects\/([^/]+)\/config$/, 0, async ({ params }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    const body = await getProjectConfig(project.key, ctx.env);
    return { status: 200, body: { ...body, effective: effectiveOf((await loadConfig(ctx.env)).config, project.key) } }; // 0.6.0 (PS, P2a)
  });

  const ONE_FIELD = new Set(['models', 'permissionMode', 'panePlacement', 'maxAgents']);
  route('PUT', /^\/api\/app\/projects\/([^/]+)\/config$/, CAP.settings, async ({ params, body }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    if (body.permissionMode === 'bypassPermissions') return err(400, 'invalid', 'bypassPermissions is never allowed'); // constraint 12: API and store both refuse
    const only = Object.keys(body).length === 1 ? Object.keys(body)[0] : null;
    let patch = body; // for the four below: exactly that one key, its value checked by the store
    if (!ONE_FIELD.has(only)) {
      // 0.6.0 (PS, P2a): plugins and skills are saved item by item (PUT .../item)
      if (only === 'plugins' || only === 'skills') return err(400, 'invalid', 'plugins and skills are saved one at a time');
      return err(400, 'invalid', 'body must be one of { models: {...} }, { permissionMode }, { panePlacement } or { maxAgents }');
    }
    try {
      return { status: 200, body: await updateProjectConfig(project.key, patch, ctx.env) };
    } catch (e) {
      if (e?.code === 'EINVAL') return err(400, 'invalid', clean(e.message, 200) ?? 'invalid config');
      if (e?.code === 'ENOENT') return err(404, 'not_found', 'project is not registered'); // removed while this request was in flight
      throw e;
    }
  });

  route('GET', /^\/api\/app\/plugins$/, 0, async () => ({ status: 200, body: { plugins: await deps.listPlugins(ctx.claudeDir) } }));

  // --- plugin and skill states at two levels (0.6.0, PS, P2a) ---

  /** 409 when nika cannot find the item a new state is for: a plugin in installed_plugins.json (any scope), a user skill (Settings) or a user or project skill (a project); else null. */
  async function unknownItem(kind, name, project) {
    if (kind === 'plugin') return (await listInstalled(ctx.claudeDir)).some((p) => p.id === name) ? null : err(409, 'not-installed', 'this plugin is not installed');
    const rows = (await listSkills({ claudeDir: ctx.claudeDir, projectDir: project?.dir })).filter((r) => r.name === name);
    if (rows.some(keyRow)) return null;
    return rows.some((r) => r.plugin) ? err(409, 'plugin-skill', "a plugin's skill has no state of its own") : err(409, 'skill-missing', 'nika cannot find this skill');
  }

  /** PUT .../item: exact keys, then kind, name and state, then the project, then (for a new state) the item must be one nika finds. */
  async function putItem(params, body) {
    if (!sameKeys(body, ITEM_KEYS)) return err(400, 'invalid', 'body must be { kind, name, state }');
    const { kind, name, state } = body;
    if (typeof kind !== 'string' || !Object.hasOwn(ITEM_NAMES, kind)) return errc(400, 'invalid', 'kind must be plugin or skill', 'EKIND');
    if (typeof name !== 'string' || !ITEM_NAMES[kind].test(name)) return errc(400, 'invalid', kind === 'plugin' ? 'name must be a plugin like name@marketplace' : 'name must be a skill name', 'ENAME');
    if (state !== null && !ITEM_STATES[kind].includes(state)) return errc(400, 'invalid', `state must be one of ${ITEM_STATES[kind].join(', ')} or null`, 'ESTATE');
    let project = null;
    if (params) {
      const found = await projectOf({ project: segment(params[0], PROJECT_KEY) });
      if (found.failure) return found.failure;
      project = found.project;
    }
    if (state !== null) {
      const { config } = await loadConfig(ctx.env);
      const own = project ? config.perProject[project.key]?.[`${kind}s`] : config.defaults?.[`${kind}s`];
      if (!(isPlain(own) && Object.hasOwn(own, name))) { // an item that already has a state here may change though nika no longer finds it
        const unknown = await unknownItem(kind, name, project);
        if (unknown) return unknown;
      }
    }
    try {
      const maps = await setItemState(project ? 'project' : 'settings', project?.key ?? null, kind, name, state, ctx.env);
      if (!project) return { status: 200, body: maps };
      return { status: 200, body: { ...maps, effective: effectiveOf((await loadConfig(ctx.env)).config, project.key) } };
    } catch (e) {
      if (e?.code === 'EINVAL' || e?.code === 'ECOUNT') return errc(400, 'invalid', clean(e.message, 200) ?? 'invalid item', e.detail ?? e.code);
      if (e?.code === 'ENOENT') return err(404, 'not_found', 'project is not registered'); // removed while this request was in flight
      throw e; // config-full: the dispatcher answers 409
    }
  }

  route('PUT', /^\/api\/app\/settings\/item$/, CAP.small, async ({ body }) => putItem(null, body));
  route('PUT', /^\/api\/app\/projects\/([^/]+)\/item$/, CAP.small, async ({ params, body }) => putItem(params, body));

  /** The registered project of an optional `?project=` (none: { project: null }). */
  const optionalProject = (query) => (query.has('project') ? projectOf({ project: query.get('project') }) : { project: null });

  route('GET', /^\/api\/app\/plugins\/installed$/, 0, async ({ query }) => {
    const { project, failure } = await optionalProject(query);
    if (failure) return failure;
    const plugins = (await listInstalled(ctx.claudeDir, project?.dir)).map(({ id, version, user, here, other }) => ({ id, version, user, here, other }));
    return { status: 200, body: { plugins } };
  });

  /**
   * A skill row as the page gets it (rule 5): for a user or project skill the folder's name is the row's `name` (the key, 0.6.0, PS,
   * P2AF), with `menuName` and `settable: false` when listSkills set them; no path, never the project folder.
   */
  const skillRow = (r) => ({
    name: clean(r.name, 200) ?? '', ...(r.menuName ? { menuName: r.menuName } : {}), ...(r.settable === false ? { settable: false } : {}),
    sources: [...r.sources], ...(r.plugin ? { plugin: r.plugin } : {}), description: r.description, userInvocable: r.userInvocable, modelInvocable: r.modelInvocable,
  });

  route('GET', /^\/api\/app\/skills$/, 0, async ({ query }) => {
    const { project, failure } = await optionalProject(query);
    if (failure) return failure;
    return { status: 200, body: { skills: (await listSkills({ claudeDir: ctx.claudeDir, projectDir: project?.dir })).map(skillRow) } };
  });

  // 0.6.0 (PS, P2a): an optional ?project= gives installed.here for that project, as /plugins/installed does
  route('GET', /^\/api\/app\/plugins\/info$/, 0, async ({ query }) => {
    const { project, failure } = await optionalProject(query);
    if (failure) return failure;
    return pluginInfo(ctx.claudeDir, query.get('name'), project?.dir);
  });

  /** A project skill's SKILL.md for the editor: { body, editable: true }, or { editable: false, reason } when nika cannot keep it as it is. */
  async function skillText(project, folder) {
    try {
      await checkProject(project);
      const text = await readTarget(project.dir, skillPath(folder), SKILL_MAX);
      if (text === null) return { editable: false, reason: 'ENOENT' };
      const reason = skillTextReason(text);
      return reason ? { editable: false, reason } : { body: text, editable: true };
    } catch (e) {
      const r = toResult(e);
      return { editable: false, reason: r.body.code ?? (r.status === 400 ? 'EENCODING' : 'ENOENT') };
    }
  }

  route('GET', /^\/api\/app\/skills\/info$/, 0, async ({ query }) => {
    const name = query.get('name');
    const plugin = query.get('plugin');
    if (plugin !== null && !PLUGIN_NAME.test(plugin)) return errc(400, 'invalid', 'plugin must be a plugin like name@marketplace', 'ENAME');
    if (name === null || !(plugin === null ? SKILL_NAME : COMMAND_NAME).test(name)) return errc(400, 'invalid', 'name must be a skill name', 'ENAME');
    const { project, failure } = await optionalProject(query);
    if (failure) return failure;
    const row = (await listSkills({ claudeDir: ctx.claudeDir, projectDir: project?.dir }))
      .find((r) => r.name === name && (plugin === null ? keyRow(r) : r.plugin === plugin));
    if (!row) return err(404, 'not_found', 'nika cannot find this skill');
    const { headers, folder } = skillDetails(row);
    const body = { name: clean(row.name, 200) ?? '', sources: [...row.sources], ...(row.plugin ? { plugin: row.plugin } : {}), headers };
    if (folder) Object.assign(body, await skillText(project, folder)); // a project skill's folder; user and plugin skills never get a body
    return { status: 200, body };
  });

  /**
   * The plan of a SKILL.md edit: the text (SF checks, a closed header with a description), the project skill from nika's own
   * listing, its file read as it is. The text keeps the file's line ends; a file nika cannot keep as it is is refused.
   */
  async function skillPlan(project, body) {
    if (body.op !== 'edit') throw fail(400, 'invalid', 'op must be edit');
    if (typeof body.name !== 'string' || !SKILL_NAME.test(body.name)) throw fail(400, 'invalid', 'name must be a skill name', 'ENAME');
    const text = checkEditText(body.text, { max: SKILL_MAX });
    const head = parseFrontmatter(text);
    if (!isPlain(head) || typeof head.description !== 'string' || !head.description.trim()) throw fail(400, 'invalid', 'SKILL.md must start with a closed --- header that has a description', 'EFRONT');
    await checkProject(project);
    const row = (await listSkills({ claudeDir: ctx.claudeDir, projectDir: project.dir })).find((r) => r.name === body.name && keyRow(r) && r.sources.includes('project'));
    if (!row) throw fail(409, 'conflict', 'this is not a skill of this project', 'ENOENT');
    const { folder } = skillDetails(row); // a settable project row always has its folder
    const rel = skillPath(folder);
    const current = await readTarget(project.dir, rel, SKILL_MAX);
    if (current === null) throw fail(409, 'conflict', 'this skill is gone; reload the list', 'ENOENT');
    const reason = skillTextReason(current);
    if (reason === 'EEOL') throw fail(409, 'refused', 'SKILL.md mixes line endings; edit it in a text editor', reason);
    if (reason) throw fail(409, 'refused', 'SKILL.md holds a control, bidi or zero-width character; edit it in a text editor', reason);
    const next = withEol(text, eolOf(current));
    if (Buffer.byteLength(next) > SKILL_MAX) throw fail(400, 'invalid', "with this file's line ends (CRLF), SKILL.md would pass 64 KB", 'EFBIG'); // the bound holds after the conversion
    return planSave(project, [{ path: rel, current, next }], ctx);
  }

  route('POST', /^\/api\/app\/projects\/([^/]+)\/skills\/preview$/, SKILL_CAP, async ({ params, body }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    if (!sameKeys(body, SKILL_EDIT_KEYS)) return err(400, 'invalid', 'body must be { op: "edit", name, text }');
    try {
      const plan = await skillPlan(project, body);
      return { status: 200, body: { files: publicFiles(plan).map((f) => ({ ...f, path: sentPath(f.path) })), hash: plan.hash } };
    } catch (e) {
      return skillResult(e);
    }
  });

  route('POST', /^\/api\/app\/projects\/([^/]+)\/skills\/apply$/, SKILL_CAP, async ({ params, body }) => {
    const { project, failure } = await projectOf({ project: segment(params[0], PROJECT_KEY) });
    if (failure) return failure;
    if (!sameKeys(body, [...SKILL_EDIT_KEYS, 'hash']) || typeof body.hash !== 'string' || !HASH.test(body.hash)) return err(400, 'invalid', 'body must be { op: "edit", name, text, hash } with the hash from the preview');
    try {
      return await withProjectLock(project.key, async () => {
        const plan = await skillPlan(project, body);
        if (plan.hash !== body.hash) throw fail(409, 'conflict', 'the skill changed since the preview; preview again', 'EHASH');
        const r = await applySave(project, plan, {}, ctx);
        return r.status === 200 ? { status: 200, body: { written: r.body.written.map(sentPath) } } : skillAnswer(r, false);
      });
    } catch (e) {
      return skillResult(e);
    }
  });

  route('GET', /^\/api\/app\/templates$/, 0, async () => ({
    status: 200,
    body: { templates: await listTemplates(path.join(configDir(ctx.env), 'templates')) },
  }));

  // --- sessions and panes ---

  route('GET', /^\/api\/app\/session\/([^/]+)\/history$/, 0, async ({ params, query }) => {
    const id = segment(params[0], UUID);
    if (!id) return err(404, 'not_found', 'no such session');
    return deps.readHistory(id, { before: query.get('before') ?? undefined, limit: query.get('limit') ?? undefined }, { claudeDir: ctx.claudeDir, cache: historyCache, now: ctx.now });
  });

  // 0.5, W8: a subagent's transcript, read like the session's own. The path is never in the request: the module finds the file in nika's own
  // listing of the session's subagents folder.
  route('GET', /^\/api\/app\/session\/([^/]+)\/subagents\/([^/]+)\/history$/, 0, async ({ params, query }) => {
    const id = segment(params[0], UUID);
    if (!id) return err(404, 'not_found', 'no such session');
    const agentId = segment(params[1], SUBAGENT_ID);
    if (!agentId) return err(404, 'not_found', 'no such subagent');
    return deps.readSubagentHistory(id, agentId, { before: query.get('before') ?? undefined, limit: query.get('limit') ?? undefined }, { claudeDir: ctx.claudeDir, cache: historyCache, now: ctx.now });
  });

  // 0.5.1, C (T59): the picture a history entry names, as { type, data } (canonical base64 of the decoded bytes). The request names an offset in
  // the transcript, never a path: the module finds the file in nika's own index. Order: session id, (agent id,) ref, then the module. Every miss
  // is one 404 `no such image` (inside the module as here), so a ref is no oracle for what a transcript holds. The ref's colon may arrive percent-encoded.
  const readImg = deps.readImage ?? readImage;
  const imageOpts = () => ({ claudeDir: ctx.claudeDir, cache: historyCache, now: ctx.now });
  route('GET', /^\/api\/app\/session\/([^/]+)\/image\/([^/]+)$/, 0, async ({ params }) => {
    const id = segment(params[0], UUID);
    if (!id) return err(404, 'not_found', 'no such session');
    const ref = segment(params[1], IMAGE_REF);
    if (!ref) return err(404, 'not_found', 'no such image');
    return readImg(id, null, ref, imageOpts());
  });

  route('GET', /^\/api\/app\/session\/([^/]+)\/subagents\/([^/]+)\/image\/([^/]+)$/, 0, async ({ params }) => {
    const id = segment(params[0], UUID);
    if (!id) return err(404, 'not_found', 'no such session');
    const agentId = segment(params[1], SUBAGENT_ID);
    if (!agentId) return err(404, 'not_found', 'no such subagent');
    const ref = segment(params[2], IMAGE_REF);
    if (!ref) return err(404, 'not_found', 'no such image');
    return readImg(id, agentId, ref, imageOpts());
  });

  route('GET', /^\/api\/app\/pane\/([^/]+)\/capture$/, 0, async ({ params, req }) => {
    const { id, e, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    // 0.5.4 (AC): the session page sends X-Nika-Typing: 1 on the first capture after an edit in its message box (some edits make no draft request at all);
    // exactly the string `1` counts, any other value is ignored. Before the capture: a capture that fails is still a sign that somebody is typing.
    if (req.headers['x-nika-typing'] === '1') stamp(id);
    // The mirror is asked without If-None-Match: the mode shown depends on the held map as well as on the rows, so the ETag
    // folds it in and the 304 is decided here (a changed held mode is never hidden behind a 304 on unchanged rows).
    const r = await deps.mirror.capture(id);
    if (r.status !== 200) return { status: r.status, body: r.body, headers: {} };
    const screen = readScreen(id, r.body.rows);
    // the input box (design W5): null while the screen has no plain box; `edit` is the pane's memory, so it is part of the ETag
    const parsed = readDraft(r.body);
    const draft = parsed && { ...parsed, edit: editMode(r.body.rows, vim.get(id) === true, plain.get(id) === true) };
    // the dialog on screen (design W1 3): read from the rows and the width only, so r.etag already covers it; null while a permission prompt parses
    const dialog = screen.prompt ? null : dialogCapture(r.body.rows, r.body.cols);
    // Claude's feedback survey (0.5, F14); surveyOf is null while a prompt or a dialog owns the slot. It depends on the pane's vim memory (vim NORMAL is not
    // answerable), which r.etag does not cover and the draft's `edit` cannot carry (the draft is null while the survey shows), so it is part of the ETag itself.
    const survey = surveyOf(r.body, { vim: vim.get(id) === true, insert: insertShown(r.body.rows) });
    // the last typed /compact of the pane's session (0.5.4, AC): app tier only, from the sweeper's memory; it changes without the screen changing, so it is part of the ETag
    const compacted = ctx.autoCompact?.noteFor(id, e) ?? null;
    const etag = crypto.createHash('sha256').update(JSON.stringify([r.etag, screen.mode, screen.modeConfirmed, draft?.edit ?? null, survey, compacted])).digest('hex').slice(0, 32);
    const headers = { ETag: `"${etag}"` };
    if (etagMatches(req.headers['if-none-match'], etag)) return { status: 304, body: null, headers };
    // a new object: the mirror's cached body is shared and stays as captured
    return { status: 200, body: { ...r.body, ...screen, draft, dialog, survey, compacted, etag }, headers };
  });

  route('GET', /^\/api\/app\/modes$/, 0, async () => {
    const e = await loadEligibility();
    const ids = [...e.panes.keys()].filter((id) => isEligible(e, id));
    const read = await mapLimit(ids, MODES_AT_ONCE, async (id) => {
      const r = await deps.mirror.capture(id).catch(() => null);
      if (r?.status !== 200) return null; // a pane whose capture fails is left out
      const { mode, modeConfirmed } = readScreen(id, r.body.rows);
      return [id, { mode, confirmed: modeConfirmed }];
    });
    // the notes of the typed /compact (0.5.4, AC): the eligible panes that have one, as the sweeper gave it
    const compacted = Object.fromEntries(ids.map((id) => [id, ctx.autoCompact?.noteFor(id, e) ?? null]).filter(([, note]) => note !== null));
    return { status: 200, body: { modes: Object.fromEntries(read.filter(Boolean)), compacted } };
  });

  /**
   * The fresh look of the keys route (T26, T54): null when the request may go on, else the response that refuses it (nothing is sent). One capture,
   * never the cached one; its own failure is the answer. In order: a bypass window with a permission prompt (409 bypass-prompt) or an unreadable
   * footer (409 screen-unclear), as before. Then, only for Send's own typing (`send`): a permission prompt, any dialog or Claude's feedback survey
   * (409 prompt-open: a digit or text typed there would answer it), and an unreadable footer with no input box (409 screen-unclear, the rule `submit`
   * uses: a dialog nika does not know may be open). A passthrough request (no `send`) never gets the second group: it is the user's own keys.
   */
  async function keysLook(id, { send }) {
    const cap = await deps.mirror.capture(id, undefined, { fresh: true });
    if (cap.status !== 200) return { status: cap.status, body: cap.body };
    const rows = cap.body.rows;
    if (bypassWindow(rows)) {
      if (promptFromRows(rows) !== null) return err(409, 'bypass-prompt', 'Answer this prompt in the terminal');
      if (modeFromRows(rows) === 'unknown') return err(409, 'screen-unclear', "nika can't tell what Claude is showing; use the terminal");
    }
    if (!send) return null;
    if (promptFromRows(rows) !== null || dialogOnScreen(rows) || surveyOrFollowUpShown(rows)) return err(409, 'prompt-open', 'A prompt, a dialog or a survey is open in Claude; answer it first');
    if (modeFromRows(rows) === 'unknown' && readDraft(cap.body) === null) return err(409, 'screen-unclear', "nika can't tell what Claude is showing; use the terminal");
    return null;
  }

  route('POST', /^\/api\/app\/pane\/([^/]+)\/keys$/, CAP.keys, async ({ params, body }) => {
    const bad = badSend(body); // 400 first, as on the other routes: `send` is the boolean true or absent
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before anything is looked at or sent
    // Enter, BTab, a digit or a paste could answer a permission prompt, and the answer route's bypass refusal does not reach
    // this route: so they look at a fresh screen first, and none is sent while a prompt mentions bypass (409 bypass-prompt) or
    // a dialog nika cannot read (its footer is unreadable) does (409 screen-unclear) (T26). Typing letters, arrows and Escape
    // stay as fast as in 0.2. The page's passthrough posts to this route too, so it is guarded as well: only the terminal itself
    // can answer such a prompt.
    // Send's own typing (`send: true`, the page's legacy text road, T54) always looks first and is also refused while a prompt, a dialog,
    // the survey or an unclear screen is up; each chunk of a long text after the first looks again (keys.js `recheck`).
    const send = body.send === true;
    if (send || answersPrompt(body)) {
      const refused = await keysLook(id, { send });
      if (refused) return refused;
    }
    const request = { text: body.text, paste: body.paste, keys: body.keys };
    return send ? deps.keys.send(id, { ...request, send: true }, { recheck: () => keysLook(id, { send }) }) : deps.keys.send(id, request);
  });

  // --- session control (0.3): each route validates, checks the pane, then hands over to the shared controller ---

  route('POST', /^\/api\/app\/pane\/([^/]+)\/mode$/, CAP.small, async ({ params, body }) => {
    if (!MODE_TARGETS.includes(body.target)) return err(400, 'invalid', `target must be one of ${MODE_TARGETS.join(', ')}`);
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id);
    const r = await control.switchMode(id, body.target);
    // Presses went out but the switch did not finish: the footer may now show a mode other than the one held, or none that
    // nika can read (a bypass footer it does not know), so the held mode (and a started pane's launch mode) must not stand in for it
    if (r.status !== 200 && r.body?.presses > 0) held.set(id, 'unknown');
    return r;
  });

  // Draft sync (0.5, W5): makes Claude's input box read the page's text. The controller does the work under the pane lock; nothing
  // of the body is logged here or there.
  route('PUT', /^\/api\/app\/pane\/([^/]+)\/draft$/, CAP.keys, async ({ params, body }) => {
    const bad = checkDraftBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.writeDraft(id, body);
  });

  // Kept text (0.5.4, LT): the message box's unsent text that the draft sync did not copy into Claude's input (long, or short but waiting), kept in the pane's tray in memory so the
  // session window can put it back when it opens again. Order: body 400, pane 404, rate 429 (its own bucket), claim, then the store. With no claim or two, a clear of a pane that holds no
  // text is 200 { kept: false } and anything else 409 no-project, changing nothing. Not a user's action (no typing stamp: it is not a keystroke to Claude), and it never touches
  // Claude's pane. The text is never logged (a store error is logged as its code only) and the 400 messages are fixed. App tier only.
  route('PUT', /^\/api\/app\/pane\/([^/]+)\/kept-draft$/, KEPT_CAP, async ({ params, body }) => {
    const bad = checkKeptBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    if (!rateAllowed('KEPT', id, KEPT_RATE)) return err(429, 'busy', `at most ${KEPT_RATE} text saves per second per pane`);
    const claim = await paneClaim(id);
    try {
      if (claim.key === null) return body.text === '' && !deps.attachments.hasText(id) ? { status: 200, body: { kept: false } } : err(409, 'no-project', "nika can't tell this session's project");
      const kept = await deps.attachments.keepText(id, claim, body.text === '' ? null : { text: body.text, shell: body.shell });
      return { status: 200, body: { kept: kept === true } };
    } catch (e) {
      attachLog(logLine(e));
      return err(500, 'internal', 'internal error');
    }
  });

  // The kept text for the session window when it opens (or comes back from the back/forward cache). Order: pane 404, then the claim. With no claim or two, a pane that holds no text answers
  // 200 { kept: null } and one that holds text 409 no-project, deleting nothing. The answer is rebuilt as exactly { kept: { text, shell } | null }, never passed through. No rate limit
  // (the page asks once per open) and no typing stamp. App tier only.
  route('GET', /^\/api\/app\/pane\/([^/]+)\/kept-draft$/, 0, async ({ params }) => {
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    const claim = await paneClaim(id);
    try {
      if (claim.key === null) return deps.attachments.hasText(id) ? err(409, 'no-project', "nika can't tell this session's project") : { status: 200, body: { kept: null } };
      return { status: 200, body: keptAnswer(await deps.attachments.readText(id, claim)) };
    } catch (e) {
      attachLog(logLine(e));
      return err(500, 'internal', 'internal error');
    }
  });

  // Send's Enter (0.5, W13): the one Enter of the page's Send, never the keys route. The controller presses it under the pane lock, only on a fresh screen
  // with no prompt and no dialog (and, with `base`, the box the page synced), in any registry state, and sends no other key. Nothing of the body is logged.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/submit$/, CAP.submit, async ({ params, body }) => {
    const bad = checkSubmitBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.submit(id, body);
  });

  // Fit (0.5, W7): the session window asks for its panel's size, the controller zooms the pane and sizes its tmux window when that is
  // safe, and gives everything back on DELETE, a lapse or a user change. Order: body 400, pane 404, rate 429 (PUT and DELETE count apart), then the controller. Bodies and
  // layouts are never logged, here or there; the log carries only window and pane ids, step names and error codes (design 10.3). App tier only: the browser tier has no such route.
  route('PUT', /^\/api\/app\/pane\/([^/]+)\/fit$/, CAP.small, async ({ params, body }) => {
    const checked = checkFitBody(body);
    if (checked.error) return err(400, 'invalid', checked.error);
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    if (!rateAllowed('PUT', id, FIT_RATE)) return err(429, 'busy', `at most ${FIT_RATE} fit requests per second per pane`);
    // 0.5.4 (P2): a page that opens, or asks to fit again (open true), also picks up a config.json edited by hand. The mode never comes from the request.
    if (checked.value.open === true) fit.setMode((await loadConfig(ctx.env)).config.fit.mode);
    return fit.hold(id, checked.value);
  });

  // Not eligibility-gated: the pane may be gone already, and the user's tmux window must still come back.
  route('DELETE', /^\/api\/app\/pane\/([^/]+)\/fit$/, CAP.small, async ({ params }) => {
    const id = segment(params[0], PANE_ID);
    if (!id) return err(400, 'invalid', 'invalid pane id');
    if (!rateAllowed('DELETE', id, FIT_RATE)) return err(429, 'busy', `at most ${FIT_RATE} fit requests per second per pane`);
    return fit.release(id);
  });

  // Scroll (0.5, W3, ADR 0018): Claude's own full-screen view, by a direction and a count or an end, never a key. Order: body 400, pane 404, then the
  // controller (10 requests/s per pane 429, the lock, the screen checks, the keys). Nothing of the body is logged here or there. App tier only.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/scroll$/, CAP.small, async ({ params, body }) => {
    const bad = checkScrollBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return scroller.scroll(id, body);
  });

  // 0.5.4 (AT): the pane's unsent attachments, for the session window when it opens (or comes back from the back/forward cache), so the chips return after the
  // page was left. Order: pane 404 (eligible Claude panes only), then the claim. With no claim or two, a pane without a tray answers 200 empty (it can never have
  // stored a file) and one with a tray 409 no-project, deleting nothing. The answer is rebuilt as exactly { files: [{ id, name, type, size }], gone: [name] }, never a
  // path; a throw is logged as its code only. Not a user's action (no typing stamp). App tier only.
  route('GET', /^\/api\/app\/pane\/([^/]+)\/attachments$/, 0, async ({ params }) => {
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    const claim = await paneClaim(id);
    try {
      if (claim.key === null) return deps.attachments.hasTray(id) ? err(409, 'no-project', "nika can't tell this session's project") : { status: 200, body: trayAnswer(null) };
      return { status: 200, body: trayAnswer(await deps.attachments.listTray(id, claim)) };
    } catch (e) {
      attachLog(logLine(e));
      return err(500, 'internal', 'internal error');
    }
  });

  // Attachments (0.5, W2): upload (JSON { name, data }, base64), delete before sending, and the send that pastes the stored paths into Claude's input
  // and presses Enter. App tier only. Order: body 400, pane 404, project 409, then the store or the sender. Exactly one route serves a stored file
  // back, the image read below (T61), and nothing of name, data, path or id is logged: a store error is logged as its code only.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/attachments$/, UPLOAD_CAP, async ({ params, body }) => {
    const bad = checkUploadBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id);
    const claim = await paneClaim(id);
    if (claim.key === null) return err(409, 'no-project', "nika can't tell this session's project");
    try {
      await deps.attachments.bindTray(id, claim); // the pane's tray for the return (0.5.4, AT): bound to this project and this Claude before the file lands in it
      return await deps.attachments.save({ pane: id, key: claim.key, name: body.name, data: body.data });
    } catch (e) {
      attachLog(logLine(e));
      return err(500, 'write-failed', 'write failed');
    }
  });

  // The paperclip's file chooser (0.5, W2-T6): the page never opens a file input (the webview's freezes the app on macOS). It asks, the shell opens
  // its own native dialog, the server reads what the user picked (src/appio.js, through fsafe) and hands the bytes to the store. Order: body 400,
  // pane 404, project 409, then the picker (one chooser of any kind at a time: 429). The answers hold ids, names, sizes, types and codes, never a path.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/attachments\/pick$/, CAP.small, async ({ params, body }) => {
    const keys = Object.keys(body);
    if (keys.length !== 1 || keys[0] !== 'room' || !Number.isInteger(body.room) || body.room < 1 || body.room > PER_MESSAGE) return err(400, 'invalid', `body must be { room: 1 to ${PER_MESSAGE} }`);
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id);
    const claim = await paneClaim(id);
    if (claim.key === null) return err(409, 'no-project', "nika can't tell this session's project");
    try {
      await deps.attachments.bindTray(id, claim); // as the upload does: the files the chooser saves land in this pane's tray
    } catch (e) {
      attachLog(logLine(e));
      return err(500, 'write-failed', 'write failed');
    }
    const reqId = deps.picker.startFiles({ pane: id, key: claim.key, room: body.room });
    return reqId ? { status: 202, body: { reqId } } : err(429, 'busy', 'a file chooser is already open');
  });

  // Not eligibility-gated, like the folder chooser's poll: the answer belongs to the request, and the pane may have gone while the dialog was open.
  route('GET', /^\/api\/app\/pane\/([^/]+)\/attachments\/pick\/([^/]+)$/, 0, async ({ params }) => {
    const id = segment(params[0], PANE_ID);
    const reqId = segment(params[1], UUID);
    const answer = id && reqId && deps.picker.filesStatus(id, reqId);
    return answer ? { status: 200, body: answer } : err(404, 'not_found', 'no such chooser request'); // unknown and another pane's read alike
  });

  // 0.5.1, C (T61): the one read-back of a stored file. The picture of an UNSENT image attachment of this pane, as { type, data }, for the composer's
  // thumbnail. Order: pane 404 (eligible Claude panes only), id 404, then the store, which answers null for every miss (unknown, another pane's, sent, not
  // an image, gone, changed on disk): one 404 `no such image`, no oracle. Registered after the chooser poll so that /attachments/pick/image is the poll's.
  // The answer is rebuilt as exactly { type, data } and only for the four image types; a throw is logged as its code only.
  route('GET', /^\/api\/app\/pane\/([^/]+)\/attachments\/([^/]+)\/image$/, 0, async ({ params }) => {
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    const attId = segment(params[1], ID);
    if (!attId) return err(404, 'not_found', 'no such image');
    let found;
    try {
      found = await deps.attachments.readImage(id, attId);
    } catch (e) {
      attachLog(logLine(e));
      return err(404, 'not_found', 'no such image');
    }
    if (!isPlain(found) || !IMAGE_TYPE_NAMES.includes(found.type) || typeof found.data !== 'string') return err(404, 'not_found', 'no such image');
    return { status: 200, body: { type: found.type, data: found.data } };
  });

  // Not eligibility-gated: the pane may be gone, and the file must still go. false for an unknown, another pane's or an already sent id (no oracle).
  route('DELETE', /^\/api\/app\/pane\/([^/]+)\/attachments\/([^/]+)$/, CAP.small, async ({ params }) => {
    const id = segment(params[0], PANE_ID);
    const att = segment(params[1], ID);
    if (!id || !att) return err(400, 'invalid', 'invalid pane or attachment id');
    stamp(id); // a user's action (0.5.4, AC); the pane may be gone, and a stamp of an unlisted pane is dropped at the next refresh
    try {
      return { status: 200, body: { removed: (await deps.attachments.remove(id, att)) === true } };
    } catch (e) {
      attachLog(logLine(e));
      return { status: 200, body: { removed: false } };
    }
  });

  route('POST', /^\/api\/app\/pane\/([^/]+)\/attach-send$/, CAP.small, async ({ params, body }) => {
    const bad = checkAttachBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return attachSend.send(id, body);
  });

  // Accept Claude's prompt suggestion (0.5, W4): the page's Tab or right arrow. Not the plain keys route: a Tab that lands after the
  // suggestion vanished or a prompt opened is the same race as T51, so the controller presses it only on a fresh screen that still shows
  // exactly `text`, and presses nothing else. Nothing of the body is logged here or there.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/suggestion$/, CAP.small, async ({ params, body }) => {
    const bad = checkSuggestionBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.acceptSuggestion(id, body);
  });

  // Answer Claude's question or plan dialog, one step per request, or decline it (0.5, W1). CAP.keys: a body is small, but the cap is the same
  // as the keys route's. checkDialogBody runs before the pane is looked up; nothing of the body (text, picks, sig) is logged here or in the controller.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/dialog$/, CAP.keys, async ({ params, body }) => {
    const bad = checkDialogBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.answerDialog(id, body);
  });

  // Answer Claude's feedback survey with one digit (0.5, F14). Order: body 400 (exactly { n, sig }), pane 404, then the controller (the lock, the screen checks,
  // the registry, the one key). Nothing of the body (the digit or the sig) is logged here or there. App tier only: the browser tier has no such route.
  route('POST', /^\/api\/app\/pane\/([^/]+)\/survey$/, CAP.small, async ({ params, body }) => {
    const bad = checkSurveyBody(body);
    if (bad) return bad;
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.answerSurvey(id, { n: body.n, sig: body.sig });
  });

  route('POST', /^\/api\/app\/pane\/([^/]+)\/answer$/, CAP.small, async ({ params, body }) => {
    const { n, sig } = body;
    if (!Number.isInteger(n) || n < 1 || n > 9 || typeof sig !== 'string' || !SIG.test(sig)) return err(400, 'invalid', 'n must be an integer 1-9 and sig 16 lowercase hex characters');
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.answer(id, { n, sig });
  });

  route('POST', /^\/api\/app\/pane\/([^/]+)\/command$/, CAP.small, async ({ params, body }) => {
    if (!isCommandText(body.text)) return err(400, 'invalid', `text must be / and a command name, optionally one space and arguments (at most ${COMMAND_MAX} characters, no control characters)`);
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.runCommand(id, body.text);
  });

  route('POST', /^\/api\/app\/pane\/([^/]+)\/end$/, CAP.small, async ({ params }) => {
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id);
    try {
      return await control.endSession(id);
    } finally {
      eligibility = null; // the pane may be gone
    }
  });

  // Stop does not take the controller's per-pane lock, so it works while a switch or a command waits
  route('POST', /^\/api\/app\/pane\/([^/]+)\/stop$/, CAP.small, async ({ params }) => {
    const { id, failure } = await eligiblePane(params[0]);
    if (failure) return failure;
    stamp(id); // a user's action (0.5.4, AC): on arrival, before the controller, also when it refuses
    return control.stop(id);
  });

  route('GET', /^\/api\/app\/commands$/, 0, async ({ query }) => {
    let projectDir;
    let applied = []; // the plugins applied to the project (0.6.0, PS, P2a: effective On and installed for it, from nika's own config, never the request): they come before the built-ins
    if (query.has('project')) {
      const { project, failure } = await projectOf({ project: query.get('project') });
      if (failure) return failure;
      projectDir = project.dir;
      applied = await pluginsOn((await loadConfig(ctx.env)).config, project, ctx.claudeDir);
    }
    return { status: 200, body: { commands: await deps.listCommands({ claudeDir: ctx.claudeDir, projectDir, applied, now: ctx.now() }) } };
  });

  route('GET', /^\/api\/app\/models$/, 0, async () => ({ status: 200, body: { models: MODEL_CATALOG } }));

  // --- agents ---

  route('POST', /^\/api\/app\/spawn$/, CAP.spawn, async ({ body }) => {
    if (body.permissionMode === 'bypassPermissions') return err(400, 'invalid', 'bypassPermissions is never allowed');
    const r = await deps.spawnAgent(body, ctx);
    if (r.status === 200) eligibility = null; // the new pane is eligible at once
    return r;
  });

  route('POST', /^\/api\/app\/orchestrator\/start$/, CAP.small, async ({ body }) => {
    const { project, failure } = await projectOf(body);
    if (failure) return failure;
    const r = await deps.startOrchestrator(project.key, ctx);
    if (r.status === 200) eligibility = null;
    return r;
  });

  // --- rules ---

  route('POST', /^\/api\/app\/rules\/preview$/, CAP.small, async ({ body }) => {
    const { project, failure } = await projectOf(body);
    return failure ?? deps.preview(project, ctx);
  });

  route('POST', /^\/api\/app\/rules\/apply$/, CAP.small, async ({ body }) => {
    const { project, failure } = await projectOf(body);
    return failure ?? deps.apply(project, { hash: body.hash, overwriteForeign: body.overwriteForeign, gitignore: body.gitignore }, ctx);
  });

  // --- removed sessions and folders (0.5.4, RM): nika's own view filter, never a process or a Claude file ---

  routes.push(...hiddenRoutes({ ctx, cap: CAP.small, snapshot: async () => (await loadEligibility()).snapshot }));

  // --- dispatch ---

  const hasBody = (req) => (req.headers['content-length'] !== undefined && req.headers['content-length'] !== '0') || req.headers['transfer-encoding'] !== undefined;

  /** Body of a write: JSON content type (415), within the cap (413), a JSON object (400). */
  async function readJson(req, cap) {
    const type = String(req.headers['content-type'] ?? '').split(';')[0].trim().toLowerCase();
    if (type !== 'application/json') return { failure: err(415, 'unsupported_media', 'Content-Type must be application/json') };
    const raw = await readBody(req, cap);
    if (raw === null) return { failure: err(413, 'too_large', `body is larger than ${cap / 1024} KB`) };
    let body;
    try {
      body = JSON.parse(raw);
    } catch {
      return { failure: err(400, 'invalid', 'body is not valid JSON') };
    }
    if (!isPlain(body) || Object.hasOwn(body, '__proto__')) return { failure: err(400, 'invalid', 'body must be a JSON object') };
    return { body };
  }

  function reply(res, r) {
    if (r.status === 304 || r.status === 204) return send(res, r.status, '', 'application/json; charset=utf-8', r.headers);
    return send(res, r.status, JSON.stringify(r.body), 'application/json; charset=utf-8', r.headers);
  }

  return async function handle(req, res, url, port) {
    const p = url.pathname;
    if (p !== '/api/app' && !p.startsWith('/api/app/')) return false;
    try {
      if (!guard(req, port)) {
        json(res, 403, { error: 'forbidden', message: 'forbidden' }); // one body for every guard failure: nothing to tell apart
        return true;
      }
      const matches = routes.map((r) => ({ r, m: r.re.exec(p) })).filter((x) => x.m);
      if (!matches.length) {
        reply(res, err(404, 'not_found', 'no such route'));
        return true;
      }
      const hit = matches.find((x) => x.r.method === req.method);
      if (!hit) {
        const allow = matches.map((x) => x.r.method).join(', ');
        send(res, 405, JSON.stringify({ error: 'method_not_allowed', message: `use ${allow}` }), 'application/json; charset=utf-8', { Allow: allow });
        return true;
      }
      let body = {};
      if (hit.r.method !== 'GET' && (hit.r.method !== 'DELETE' || hasBody(req))) {
        const parsed = await readJson(req, hit.r.cap);
        if (parsed.failure) {
          reply(res, parsed.failure);
          return true;
        }
        body = parsed.body;
      }
      reply(res, await hit.r.handler({ params: hit.m.slice(1), query: url.searchParams, body, req }));
    } catch (e) {
      if (e?.configFull && !res.headersSent) { // 0.6.0 (PS, P2a): any store write that would pass 256 KB; nothing was written
        reply(res, errc(409, 'config-full', e.message, 'EFBIG'));
        return true;
      }
      console.error(`nika: ${req.method} ${p.slice(0, 200)} failed:`, e);
      if (!res.headersSent) reply(res, err(500, 'internal', 'internal error'));
      else res.destroy(e);
    }
    return true;
  };
}
