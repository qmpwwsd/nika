// Spawns agents in tmux panes (contract §3, §8; ADR 0007). spawnAgent() runs in the nika server or CLI: it validates the
// request, stores the brief and settings in nika's state dir and splits a pane that runs `nika _run-agent <key> <name>`.
// runAgent() is that wrapper: it re-validates what it reads, records the session, and runs claude with the safety flags.
// The brief never passes through tmux argv. Nesting (0.4, ADR 0013): a spawn may name a parent pane; its role and depth come only from
// tmux's own tags on that pane, never from the request, argv, env or a file. Leaf module: every dependency comes in through ctx.
import crypto from 'node:crypto';
import fs from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { spawn as nodeSpawn } from 'node:child_process';
import { loadConfig, effectiveAgents, effectiveModels, ensureRun } from './store.js';
import { reportsDir } from './paths.js';
import { ensureDir, writeAtomic } from './fwrite.js';
import { openRegular, readAt, readHead } from './fsafe.js';
import { listPanes, paneDead } from './collect/tmux.js';
import { clean } from './text.js';
import { NO_TMUX_SERVER } from './tmuxerr.js';
import { compactLaunch, compactEnv, PCT_ENV } from './compact.js';
import { isKind, kindFromModel } from './labels.js';
import { PROJECT_KEY, AGENT_NAME, parseAgentTag, MODEL_ID, TMUX_SESSION, PANE_ID, RC_PREFIX, RC_NAME, PERMISSION_MODES, UUID, RUN_ID } from './ids.js';
import { AGENTS_WINDOW, MIN_COLS, MIN_ROWS, PLACE_FORMAT, parsePlaceRows, readPlaceListing, isStrictPaneListing, parentTags, isAgentsWindow, place } from './place.js';
import { fail, binsMissing, tmux, tmuxFail, tagPane, earlyExit, sessionNameFor, reduceRc, permissionFlags, launchMode, tmuxLiteral } from './orchestrate.js';

const BRIEF_MAX = 64 * 1024;
const AGENT_JSON_MAX = 4096;
const GUARD_TEMPLATE = new URL('../templates/guard-prompt.txt', import.meta.url);
const GUARD_ORCHESTRATOR = new URL('../templates/guard-orchestrator.txt', import.meta.url);
// tmux's record of nika's panes: pane id, whether the pane is dead (remain-on-exit keeps it, tags and all), the tags tagPane sets
// (`@nika-role`, `@nika-agent` = `<project key>/<name>`, `@nika-depth`, `@nika-parent`), then the session and window names (free text, so last);
// `@nika-kind` (0.5, W9) is a label only and no cap, check or tree reads it, so this listing does not ask for it
const AGENT_LIST = '#{pane_id}\t#{pane_dead}\t#{@nika-role}\t#{@nika-agent}\t#{@nika-depth}\t#{@nika-parent}\t#{session_name}\t#{window_name}';
const DENIED_TOOLS = ['Bash(nika:*)', 'Bash(tmux:*)', 'Bash(claude:*)', 'Bash(git add:*)', 'Bash(git commit:*)', 'Bash(git push:*)'];
// A sub-orchestrator may run `nika spawn` and `nika status` and nothing else of nika (advisory, like every list here: rules constraint 12)
const SUB_ALLOWED = new Set(['spawn', 'status']);
const SUB_ROLE = 'sub-orchestrator';
const MAX_DEPTH = 3;
// `<name>.agent.json`: the keys it has had since 0.4, and with the three a resume needs (0.6.0, RES); sorted, as they are compared
const LEGACY_KEYS = 'compact,depth,model,parent,permissionMode,rc,role';
const RECORD_KEYS = 'compact,depth,kind,model,parent,parentName,permissionMode,rc,role,run';

/**
 * The `--disallowedTools` of a role. An agent keeps the whole list. A sub-orchestrator keeps it except `Bash(nika:*)`, which becomes
 * one rule for bare `nika` and one `Bash(nika <sub>:*)` per command of the CLI's table (`commands`, from src/cli.js) other than spawn and
 * status, so a command added to the table is denied by default. Without a table it falls back to denying all of nika.
 */
export function deniedTools(role, commands) {
  const table = Array.isArray(commands) && commands.length && commands.every((c) => typeof c === 'string' && /^[\w-]+$/.test(c));
  if (role !== SUB_ROLE || !table) return DENIED_TOOLS;
  return [...DENIED_TOOLS.slice(1), 'Bash(nika)', ...commands.filter((c) => !SUB_ALLOWED.has(c)).map((c) => `Bash(nika ${c}:*)`)];
}
const DENY = ['Read(**/.env*)', 'Edit(**/.env*)', 'Read(**/*.key)', 'Edit(**/*.key)'];
// The agent's --settings: the deny list, and nika's reports dir as an extra working directory. Not `--add-dir`: since 2.1.326 Claude Code asks
// to trust an --add-dir folder every time claude starts ("No, exit", Esc or a stray Enter ends the agent, and nika cannot read that screen),
// and it loads the `.claude/commands` of an --add-dir folder, which every agent of the project can write to. A folder in
// `permissions.additionalDirectories` is not asked about and loads nothing (spike S-ADD, 2026-11-17).
export const agentSettings = (dir) => JSON.stringify({ permissions: { deny: DENY, additionalDirectories: [dir] } });
const isPlainObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
// The brief is claude's positional prompt after `--`; a lone word such as `update` or `doctor` can be read as a subcommand.
const isOneWord = (brief) => !/\s/.test(brief.trim());

// --- spawnAgent ---------------------------------------------------------------------------------------------------

const invalid = (message) => ({ failure: fail(400, 'invalid', message) });

/** Request fields → { value } or { failure }. Nothing from the request reaches a path or a shell. */
function parseRequest(req) {
  if (!isPlainObject(req)) return invalid('request must be an object');
  const { project, name, model, brief, permissionMode, under, session, rc, role = 'agent', kind, parent } = req;
  if (typeof project !== 'string' || !PROJECT_KEY.test(project)) return invalid('invalid project key');
  if (typeof name !== 'string' || !AGENT_NAME.test(name)) return invalid('invalid agent name');
  if (name === 'orchestrator') return invalid('orchestrator is reserved'); // the main orchestrator's tag is `<key>/orchestrator`: keep the two forms apart
  if (typeof model !== 'string' || !MODEL_ID.test(model)) return invalid('invalid model');
  if (typeof brief !== 'string' || !brief.trim() || brief.includes('\0')) return invalid('brief must be a non-empty string without NUL');
  if (isOneWord(brief)) return invalid('brief must be more than one word');
  if (Buffer.byteLength(brief) > BRIEF_MAX) return invalid(`brief is larger than ${BRIEF_MAX / 1024} KB`);
  if (permissionMode === 'bypassPermissions') return invalid('bypassPermissions is never allowed');
  if (permissionMode !== undefined && !PERMISSION_MODES.includes(permissionMode)) return invalid('invalid permissionMode');
  if (under !== undefined && (typeof under !== 'string' || !PANE_ID.test(under))) return invalid('invalid under pane');
  if (session !== undefined && (typeof session !== 'string' || !TMUX_SESSION.test(session))) return invalid('invalid session name');
  if (rc !== undefined && rc !== 'off' && (typeof rc !== 'string' || !RC_PREFIX.test(rc))) return invalid('invalid rc');
  if (role !== 'agent' && role !== 'orchestrator') return invalid('invalid role');
  // the label of an agent's row (0.5, W9): one of the seven words of KINDS, never for a sub-orchestrator (its role tag is its label)
  if (kind !== undefined && !isKind(kind)) return invalid('invalid kind: use coder, reviewer, tester, designer, scout, writer or agent');
  if (kind !== undefined && role === 'orchestrator') return invalid('kind is for agents: a sub-orchestrator always shows sub-orchestrator');
  if (parent !== undefined && (typeof parent !== 'string' || !PANE_ID.test(parent))) return invalid('invalid parent pane');
  return { value: { project, name, model, brief, permissionMode, under, session, rc, role, kind, parent } };
}

// Spawns of one project run one at a time, so the caps count the pane the previous spawn just created (a CLI process and the app
// server each have their own queue: they can still race by one pane, T36).
// 0.6.0 (RES): the launch of a resumed child runs in the same queue.
const queues = new Map();
export function serial(key, fn) {
  const run = (queues.get(key) ?? Promise.resolve()).then(fn);
  const tail = run.catch(() => {}).then(() => {
    if (queues.get(key) === tail) queues.delete(key);
  });
  queues.set(key, tail);
  return run;
}

/**
 * `tmux list-panes -a` in AGENT_LIST form → Map<paneId, tags>. Every tag is kept as tmux wrote it: only an exact match is trusted later.
 * `pane_dead` is read with paneDead (src/collect/tmux.js), the one rule of every listing: a pane that is dead (remain-on-exit; exactly `1`) is
 * left out, so it is never live (the caps, the duplicate-name check) and never a parent. A value that is neither `0` nor `1` is unknown (0.5, owner
 * ruling): the row stays and counts as live, the cautious way for the caps and the duplicate-name check, and carries `unknown: true`, so
 * resolveParent never takes it for a parent.
 */
async function readTags(ctx) {
  const { stdout } = await tmux(ctx, 'list-panes', '-a', '-F', AGENT_LIST);
  const tags = new Map();
  for (const line of String(stdout).split('\n')) {
    const [pane, dead = '', role = '', agent = '', depth = '', parent = '', session = '', ...window] = line.split('\t');
    const gone = paneDead(dead);
    if (PANE_ID.test(pane ?? '') && gone !== true) tags.set(pane, { role, agent, depth, parent, session, window: window.join('\t'), unknown: gone === null });
  }
  return tags;
}

/**
 * Live agents and sub-orchestrators of a project as [{ pane, name, role, parent, depth }]: the panes in any tmux session with
 * `@nika-role` agent or sub-orchestrator and an `@nika-agent` tag `<key>/<name>` for this key (F5), plus the panes this process started
 * (nika's own record of a pane wins over the tags on it). `<name>.pane` files are agent-writable and display-only: they never count.
 * A `@nika-parent` that is not a pane id is no parent.
 */
function liveAgents(ctx, key, tags, panes) {
  const live = new Map();
  for (const [pane, t] of tags) {
    const parsed = t.role === 'agent' || t.role === SUB_ROLE ? parseAgentTag(t.agent) : null;
    if (parsed?.[0] === key) live.set(pane, { pane, name: parsed[1], role: t.role, parent: PANE_ID.test(t.parent) ? t.parent : null, depth: /^[123]$/.test(t.depth) ? Number(t.depth) : null });
  }
  for (const [pane, rec] of ctx.started ?? []) {
    if (!panes.has(pane)) ctx.started.delete(pane);
    else if (!tags.has(pane)) continue; // dead (remain-on-exit): readTags left it out, so it is not live even though this process started it
    else if (rec.key === key && (rec.role === 'agent' || rec.role === SUB_ROLE)) live.set(pane, { pane, name: rec.name, role: rec.role, parent: rec.parent ?? null, depth: rec.depth ?? null });
  }
  return [...live.values()];
}

/**
 * What a parent pane is to `project`, from its tags alone: 'main' (the project's main orchestrator), 'sub' (one of its
 * sub-orchestrators), or null for any other pane that carries a nika role: an agent, anything of another project, a tag that does not
 * parse, a depth that does not fit the role, an unknown role value. `@nika-depth` is only a consistency check here.
 */
function kindOf(t, project) {
  switch (t.role) {
    case 'orchestrator': {
      // tagged `<key>/orchestrator` (0.4: start, resume, adopt), or a 0.3 pane with no tag at all in the project's session, window `orchestrator`
      const main = t.agent === `${project.key}/orchestrator` || (t.agent === '' && t.session === sessionNameFor(project) && t.window === 'orchestrator');
      return main && (t.depth === '' || t.depth === '1') ? 'main' : null;
    }
    case SUB_ROLE: {
      // 0.6.0 (RES): the name `orchestrator` is the main orchestrator's alone, so a sub-orchestrator tagged with it contradicts itself
      const tag = parseAgentTag(t.agent);
      return tag?.[0] === project.key && tag[1] !== 'orchestrator' && t.depth === '2' ? 'sub' : null;
    }
    default:
      return null;
  }
}

const LEVELS = 'nika allows three levels (orchestrator, sub-orchestrators, their agents). Nothing was started.';

/**
 * Who the new pane's parent is and how deep it sits: { parent: paneId | null, depth: 1 | 2 | 3 } or { failure }. The depth follows the
 * parent's role in tmux's record (main orchestrator → 2, sub-orchestrator → 3, "you" → 1); nothing about it is read from the request,
 * argv, env or a file. "You" is only: no parent named, a pane with no `@nika-role` at all (a shell, the page's header), or, for the CLI
 * (`ctx.lenientParent`, its parent is `$TMUX_PANE`), a pane that tmux does not list. A page request naming a pane that is gone is 404.
 * Any other pane that carries a nika role and is not this project's orchestrator or sub-orchestrator is 409 `depth`: an agent can't
 * parent, and neither can anything of another project or with a tag that does not agree. A sub-orchestrator is started only under
 * the main orchestrator.
 * 0.6.0 (RES): the answer also has `parentName`, what the new pane's record calls its parent: 'orchestrator', the name in the parent
 * sub-orchestrator's tag, or null for "you". `strictParent` ignores `ctx.lenientParent`: a named parent that tmux does not list is 404.
 */
export function resolveParent(v, project, tags, ctx, { strictParent = false } = {}) {
  const t = v.parent ? tags.get(v.parent) : undefined;
  if (v.parent && !t && (strictParent || !ctx.lenientParent)) return { failure: fail(404, 'not_found', 'The parent session is no longer running, so nothing was started.') };
  const kind = t && t.role !== '' ? kindOf(t, project) : null;
  // 0.6.0 (RES): a sub-orchestrator tagged with the main orchestrator's name is named by its pane id, never by that word
  const who = () => {
    const name = parseAgentTag(t.agent)?.[1];
    return (t.role === SUB_ROLE && name === 'orchestrator' ? null : clean(name, 48)) ?? v.parent;
  };
  if (t && t.role !== '' && !kind) {
    return { failure: fail(409, 'depth', `${who()} can't start agents for this project: only this project's orchestrator and its sub-orchestrators can. Nothing was started.`) };
  }
  // fail closed: a pane whose pane_dead tmux did not print as 0 or 1 may be dead, so it is never accepted as a parent (it still counts as live below)
  if (kind && t.unknown) {
    return { failure: fail(409, 'depth', `${who()} can't start agents right now: tmux did not say whether that session still runs. Nothing was started.`) };
  }
  const depth = kind === 'main' ? 2 : kind === 'sub' ? 3 : 1;
  if (v.role === 'orchestrator' && depth !== 2) return { failure: fail(409, 'depth', `That session can't start a sub-orchestrator. Only the main orchestrator can: ${LEVELS}`) };
  const parentName = kind === 'main' ? 'orchestrator' : kind === 'sub' ? parseAgentTag(t.agent)[1] : null;
  return { parent: kind ? v.parent : null, depth, parentName };
}

const limitFail = (scope, running, max, message) => ({ status: 409, body: { error: 'limit', message, scope, running, max } });

/** One placement line on stderr. It names the step and the reason only: never listing text, a tag, a name or a path. */
const sayPlacement = (ctx, text) => (ctx.stderr ?? process.stderr).write(`nika: spawn placement${text}\n`);

/**
 * After the split into an agents window (0.5.4, ADR 0021): list the window again, re-tile it only if the listing can be trusted as a whole
 * (readPlaceListing) and it still holds nothing but this project's agents (and the new pane), then read it back. Best effort: the agent
 * already runs, so a failure or a changed window only logs the step and tmux's exit code (never layout text, a name or a path) and never fails the spawn.
 */
async function tileAgents(ctx, key, win, pane) {
  const say = (text) => sayPlacement(ctx, text);
  let step = 'relist';
  try {
    const listing = (await tmux(ctx, 'list-panes', '-t', win, '-F', PLACE_FORMAT)).stdout;
    const read = readPlaceListing(listing);
    if (!read.trusted) return say(': the agents window listing could not be trusted, so it was not re-tiled');
    if (!isAgentsWindow({ rows: read.rows, key, win, pane })) return say(': the agents window changed, so it was not re-tiled');
    step = 'tile';
    await tmux(ctx, 'select-layout', '-t', win, 'tiled');
    step = 'readback';
    const after = parsePlaceRows((await tmux(ctx, 'list-panes', '-t', win, '-F', PLACE_FORMAT)).stdout);
    if (after.some((r) => r.win === win && (r.w < MIN_COLS || r.h < MIN_ROWS))) say(`: a pane of the agents window is below ${MIN_COLS}x${MIN_ROWS}`);
  } catch (err) {
    say(` failed (${step} ${/^[\w-]{1,20}$/.test(String(err?.code)) ? String(err.code) : 'error'})`);
  }
}

/** `.last-pane` as a pane id, or null when missing, malformed or not a safe file. */
async function lastPane(dir) {
  const id = await readHead(path.join(dir, '.last-pane'), 32).then((t) => t.trim(), () => null);
  return id && PANE_ID.test(id) ? id : null;
}

/**
 * The one path that starts a child's pane, for a spawn and (0.6.0, RES) for the resume of a child: listing, parent, caps, placement,
 * `<name>.agent.json`, split, tag, tile, early exit, title. The caller runs it inside serial(project.key). It refuses by itself
 * (400 `invalid`, before any tmux call or write) a name that is not AGENT_NAME or is `orchestrator`, `bypassPermissions`, a role that
 * is neither `agent` nor `sub-orchestrator`, and a resume id that is not a UUID.
 * @param {object} v { name, model, permissionMode, rc, role: 'agent'|'sub-orchestrator', kind (null for a sub-orchestrator),
 *   parent?: pane id|null, under?, session?, strictParent?, depth?: refused (409 depth) when the parent gives another,
 *   resume?: the session id the wrapper resumes instead of starting one, prepare?: async (reportsDir) => run|null, called once, after
 *   every check that can refuse and before `<name>.agent.json` is written; its answer is the `run` of the record }
 * @returns {Promise<{ status: number, body: object }>}
 */
export async function launchPane(v, project, config, ctx) {
  // 0.6.0 (RES): every caller's pane starts here, so these are refused here too: the name goes into the file names and tmux argv
  // (`select-pane -T` expands formats), the mode into claude's argv, the role into the record and the pane's tag
  if (typeof v.name !== 'string' || !AGENT_NAME.test(v.name)) return fail(400, 'invalid', 'invalid agent name');
  if (v.name === 'orchestrator') return fail(400, 'invalid', 'orchestrator is reserved');
  if (v.permissionMode === 'bypassPermissions') return fail(400, 'invalid', 'bypassPermissions is never allowed');
  if (v.role !== 'agent' && v.role !== SUB_ROLE) return fail(400, 'invalid', 'invalid role');
  // the id becomes an argument of the wrapper: refused before any tmux call
  if (v.resume !== undefined && !(typeof v.resume === 'string' && UUID.test(v.resume))) return fail(400, 'invalid', 'invalid session id');
  // The same `-a` read gives the collector's map and, for check (c), the text it was parsed from (no second tmux call).
  let paneRead = '';
  const recording = async (...call) => {
    const out = await ctx.exec(...call);
    paneRead = String(out?.stdout ?? '');
    return out;
  };
  const { panes, error } = await listPanes(recording, ctx.tmuxBin);
  // A failed listing is "no panes yet" only when tmux says no server runs (NO_TMUX_SERVER): the spawn then creates the project session below.
  // Any other failure fails closed (502 tmux_failed, nothing created): the parent, the depth and both caps are read from this listing, and
  // an unreadable listing is not an empty one. listPanes keeps only a string, so the raw error comes from the tag listing: ENOENT is "tmux unavailable".
  let tags = null;
  if (error) {
    let raw = null;
    try {
      await readTags(ctx);
    } catch (err) {
      raw = err;
    }
    if (!raw) return tmuxFail({ message: error.replace(/^tmux unavailable: /, '') }); // the two listings disagree: trust neither
    if (raw.code === 'ENOENT' || !NO_TMUX_SERVER.test(String(raw.stderr || raw.message || ''))) return tmuxFail(raw);
    tags = new Map();
  }

  const underPane = v.under ? panes.get(v.under) : null;
  if (v.under && !underPane) return fail(404, 'not_found', 'under pane not found');
  if (underPane && v.session && underPane.session !== v.session) return fail(400, 'invalid', 'under pane is in another tmux session');
  // the session name is a pane's tmux session, not a request value: a name nika cannot target (one with a space, a dot or a `#`) is refused before any read or write
  if (underPane && !TMUX_SESSION.test(underPane.session ?? '')) return fail(400, 'invalid', 'That pane is in a tmux session nika cannot target.');

  const dir = reportsDir(project.key, ctx.env);
  if (!tags) {
    try {
      tags = await readTags(ctx);
    } catch (err) {
      return tmuxFail(err);
    }
  }
  const asked = { parent: v.parent, role: v.role === SUB_ROLE ? 'orchestrator' : 'agent' };
  const who = resolveParent(asked, project, tags, ctx, { strictParent: v.strictParent });
  if (who.failure) return who.failure;
  if (v.depth !== undefined && who.depth !== v.depth) return fail(409, 'depth', 'That session is no longer where it was in the tree, so nothing was started.');
  // With nothing asked for, the agent opens beside its parent, so an orchestrator adopted from the user's own tmux session keeps its
  // children with it; a parent session name that is not a valid TMUX_SESSION is not used (today's rule: the project's session).
  const parentSession = who.parent ? tags.get(who.parent)?.session : undefined;
  const session = v.session ?? underPane?.session ?? (TMUX_SESSION.test(parentSession ?? '') ? parentSession : sessionNameFor(project));
  // No such session: the project's own is created below with this agent's pane; a session someone else named is not nika's to create.
  const exists = Boolean(underPane) || [...panes.values()].some((p) => p.session === session);
  if (!exists && session !== sessionNameFor(project)) return fail(404, 'not_found', `tmux session ${session} not found`);
  const live = liveAgents(ctx, project.key, tags, panes);
  if (live.some((e) => e.name === v.name)) return fail(409, 'conflict', `agent ${v.name} is already running`);
  // the project's cap first, then the parent's own: sub-orchestrators and agents count the same
  const { maxAgents: max, panePlacement } = effectiveAgents(config, project.key);
  const cap = Math.min(3 * max, 24);
  const own = live.filter((e) => e.parent === who.parent).length;
  const name = clean(project.name, 60) ?? 'This project';
  const more = config.perProject[project.key]?.maxAgents === undefined
    ? 'Wait for one to finish, or raise “Agents per orchestrator” in Settings.'
    : 'Wait for one to finish, or raise “Per orchestrator” on this project’s New agents card.'; // the project's own limit beats Settings'
  if (live.length >= cap) return limitFail('project', live.length, cap, `${name} already runs ${live.length} of ${cap} agents, the most one project can run. Wait for one to finish.`);
  if (own >= max) {
    return limitFail('parent', own, max, who.parent
      ? `That session already runs ${own} of ${max} agents of its own. ${more}`
      : `You already run ${own} of ${max} agents spawned from nika in ${name}. ${more}`);
  }

  // Where the pane goes (0.5.4, ADR 0021): one listing of the session, read before any file is written, so a failed listing leaves nothing behind.
  // A session that does not exist yet is created below with this agent's pane as its first.
  let plan = { op: 'session', placement: 'session' };
  if (exists) {
    let listing;
    try {
      listing = (await tmux(ctx, 'list-panes', '-s', '-t', `=${session}`, '-F', PLACE_FORMAT)).stdout;
    } catch (err) {
      return tmuxFail(err);
    }
    const last = panePlacement === 'under-last' ? await lastPane(dir) : null;
    const first = readPlaceListing(listing);
    if (!first.trusted) sayPlacement(ctx, ': the session listing could not be trusted, so a new agents window opened'); // 0.5.4 SF (P1): like the second listing's line, so a quiet new window is explained
    // 0.5.4 SF (item 14): whose tree each pane is in comes from the `-a` read above (its text, `paneRead`); no new tmux call
    plan = place({ rows: first.rows, key: project.key, parent: who.parent, under: v.under, last, placement: panePlacement, parents: parentTags(paneRead) });
    // A split goes only to a pane that the collector's own `-a` read lists in this session (review M1, check c), and only when that read is trusted as a
    // whole (round 4, review R1-1): every non-empty line has all the format's fields and no pane id is on two lines. The collector's map alone is not
    // enough: its parse accepts a short line and lets a later row win, so a forged row for a foreign pane, in a value that the placement listing does not
    // carry (`@nika-parent`, `@nika-depth`, `@nika-kind`, the pane's current command), would put that pane in this session beside a forged placement row.
    // What is left is a race between the reads (a pane created or moved between them is not split into, and a new window opens).
    if (plan.op === 'split' && (!isStrictPaneListing(paneRead) || panes.get(plan.target)?.session !== session)) plan = v.under ? { op: 'window', placement: 'window', moved: true } : { op: 'window', placement: 'window' };
  }

  await ensureDir(dir);
  const run = (await v.prepare?.(dir)) ?? null; // nothing refuses from here on but tmux itself: spawn writes its brief and finds its run here
  const { role, kind } = v;
  // auto-compact (ADR 0014): decided now from this pane's own model; _run-agent re-checks it and turns it into the env of claude
  const launch = compactLaunch(v.model, config.compaction);
  const compact = launch ? { window: launch.window, pct: launch.env[PCT_ENV] } : null;
  const record = { model: v.model, permissionMode: v.permissionMode, rc: v.rc, role, parent: who.parent, depth: who.depth, compact, parentName: who.parentName, run, kind };
  await writeAtomic(dir, `${v.name}.agent.json`, `${JSON.stringify(record)}\n`);

  let pane;
  try {
    const wrapper = ['-P', '-F', '#{pane_id}', '--', ...ctx.nikaArgv, '_run-agent', project.key, v.name, ...(v.resume ? ['--resume', v.resume] : [])];
    const cwd = ['-c', tmuxLiteral(project.dir)];
    const argv = plan.op === 'split' ? ['split-window', plan.dir, '-t', plan.target, ...cwd, ...wrapper]
      : plan.op === 'window' ? ['new-window', '-d', '-t', `=${session}:`, '-n', AGENTS_WINDOW, ...cwd, ...wrapper]
        : ['new-session', '-d', '-s', session, '-n', AGENTS_WINDOW, ...cwd, '-x', '200', '-y', '50', ...wrapper];
    const { stdout } = await tmux(ctx, ...argv);
    pane = stdout.trim();
  } catch (err) {
    return tmuxFail(err);
  }
  if (!PANE_ID.test(pane)) return fail(502, 'tmux_failed', 'tmux did not return a pane id');
  ctx.started?.set(pane, { key: project.key, name: v.name, sessionId: v.resume ?? null, role, parent: who.parent, depth: who.depth, mode: launchMode(v.permissionMode) });
  await tagPane(ctx, pane, role, `${project.key}/${v.name}`, who.depth, who.parent, kind);
  if (plan.tile) await tileAgents(ctx, project.key, plan.tile, pane);
  const exited = await earlyExit(ctx, pane, v.resume);
  if (exited) {
    ctx.started?.delete(pane);
    return exited;
  }
  // The agent is already running: a failure below only costs the title or the under-last placement.
  await writeAtomic(dir, '.last-pane', `${pane}\n`).catch(() => {});
  await tmux(ctx, 'select-pane', '-t', pane, '-T', `[${pane}] ${v.name}`).catch(() => {});
  return {
    status: 200,
    body: { pane, session, sessionId: v.resume ?? null, kind, placement: plan.placement, ...(plan.moved ? { moved: 'under' } : {}), reports: { dir, session: `${v.name}.session`, report: `${v.name}.md`, rc: `${v.name}.rc`, remote: `${v.name}.remote` } },
  };
}

/**
 * What launchPane needs of a spawn request, in the record's own words, plus `prepare`: the brief, then (0.6.0, RES) the run of the
 * saved orchestrator, so that a resume of it can bring this child back.
 */
function spawnSpec(v, project, config, ctx) {
  // Remote Control name: <prefix>-<name>; prefix = req.rc, else the setting, else the project's session name (<= 20 chars)
  const prefix = v.rc === 'off' ? null : (v.rc ?? (config.remoteControl.enabled ? config.remoteControl.prefix || sessionNameFor(project) : null));
  const rc = prefix ? reduceRc(`${reduceRc(prefix, project.key)}-${v.name}`, '', true) : '';
  const role = v.role === 'orchestrator' ? SUB_ROLE : 'agent';
  // the label (0.5, W9): the request's kind, else the one this spawn's own model names among the project's role models; a sub-orchestrator
  // has none. It labels the row and, 0.6.0 (RES), is kept in agent.json for a resume; it never reaches claude.
  const kind = role === 'agent' ? (v.kind ?? kindFromModel(v.model, effectiveModels(config, project.key))) : null;
  const permissionMode = v.permissionMode ?? effectiveAgents(config, project.key).permissionMode;
  // the pick as this spawn read it: ensureRun answers null when another one, or none, is saved by now
  const pick = config.perProject[project.key]?.orchestratorSessionId;
  const prepare = async (dir) => {
    await writeAtomic(dir, `${v.name}.brief.md`, v.brief);
    return pick ? ensureRun(project.key, pick, ctx.env).catch(() => null) : null; // a run that cannot be saved only costs a later resume, never this spawn
  };
  return { name: v.name, model: v.model, permissionMode, rc, role, kind, parent: v.parent, under: v.under, session: v.session, prepare };
}

/**
 * @param {object} req  POST /api/app/spawn body (contract §3); optional `rc`: "off" or an RC_PREFIX overriding the setting
 * @param {object} ctx  { env, exec, tmuxBin, claudeBin, nikaArgv, started }
 * @returns {Promise<{ status: number, body: object }>} `sessionId` is null: only _run-agent knows it
 */
export async function spawnAgent(req, ctx) {
  const parsed = parseRequest(req);
  if (parsed.failure) return parsed.failure;
  const missing = binsMissing(ctx);
  if (missing) return missing;
  if (!Array.isArray(ctx.nikaArgv) || !ctx.nikaArgv.length || !ctx.nikaArgv.every((a) => typeof a === 'string' && a && !a.includes('\0'))) {
    return fail(500, 'internal', 'nikaArgv must be a non-empty array of strings');
  }
  const { config } = await (ctx.loadConfig ?? loadConfig)(ctx.env); // ctx.loadConfig: tests only, to pin the bypass check below on a config load would never give
  const project = config.projects.find((p) => p.key === parsed.value.project);
  if (!project) return fail(404, 'not_found', 'project is not registered');
  if (effectiveAgents(config, project.key).permissionMode === 'bypassPermissions') return fail(400, 'invalid', 'bypassPermissions is never allowed');
  try {
    return await serial(project.key, () => launchPane(spawnSpec(parsed.value, project, config, ctx), project, config, ctx));
  } catch (err) {
    return fail(500, 'internal', `${err.code ?? 'error'}: ${clean(err.message, 200) ?? 'failed'}`);
  }
}

// --- runAgent -----------------------------------------------------------------------------------------------------

// Exit codes of contract §7: 3 = refused (the stored files are not what spawn wrote), 1 = runtime error.
const refusal = (message) => Object.assign(new Error(message), { code: 'EREFUSED' });
const REFUSED = new Set(['EREFUSED', 'ENOTREG', 'EOWNER', 'ENLINK', 'ELOOP']);

async function readBrief(file) {
  const { handle, st } = await openRegular(file);
  try {
    if (st.size > BRIEF_MAX) throw refusal(`brief is larger than ${BRIEF_MAX / 1024} KB`);
    const brief = await readAt(handle, 0, st.size);
    if (!brief.trim() || brief.includes('\0')) throw refusal('brief is empty or contains NUL');
    if (isOneWord(brief)) throw refusal('brief must be more than one word');
    return brief;
  } finally {
    await handle.close();
  }
}

/**
 * `<name>.agent.json` -> { model, permissionMode, rc, role, parent, depth, compact, parentName, run, kind, legacy }; every field is
 * checked again and exactly one of two key sets is accepted. The values must agree: depth 1 is a root (no parent), anything deeper has
 * a parent pane, and a sub-orchestrator is depth 2. `compact` is null (auto-compact off) or exactly { window, pct } with the checks of
 * src/compact.js; it comes back as the env to add. 0.6.0 (RES): the older seven keys come back `legacy: true` with `parentName`, `run`
 * and `kind` null. Throws EREFUSED, or the code of fsafe.
 */
export async function readAgentJson(file) {
  const { handle, st } = await openRegular(file);
  let raw;
  try {
    if (st.size > AGENT_JSON_MAX) throw refusal('agent.json is too large');
    raw = await readAt(handle, 0, st.size);
  } finally {
    await handle.close();
  }
  let j;
  try {
    j = JSON.parse(raw);
  } catch {
    throw refusal('agent.json is not valid JSON');
  }
  const keys = isPlainObject(j) ? Object.keys(j).sort().join() : '';
  const legacy = keys === LEGACY_KEYS;
  if (!legacy && keys !== RECORD_KEYS) throw refusal('agent.json has unexpected fields');
  if (typeof j.model !== 'string' || !MODEL_ID.test(j.model)) throw refusal('agent.json: invalid model');
  if (j.permissionMode === 'bypassPermissions') throw refusal('bypassPermissions is never allowed');
  if (!PERMISSION_MODES.includes(j.permissionMode)) throw refusal('agent.json: invalid permissionMode');
  if (typeof j.rc !== 'string' || (j.rc !== '' && !RC_NAME.test(j.rc))) throw refusal('agent.json: invalid rc');
  if (j.role !== 'agent' && j.role !== SUB_ROLE) throw refusal('agent.json: invalid role');
  if (!Number.isInteger(j.depth) || j.depth < 1 || j.depth > MAX_DEPTH) throw refusal('agent.json: invalid depth');
  if (j.parent !== null && (typeof j.parent !== 'string' || !PANE_ID.test(j.parent))) throw refusal('agent.json: invalid parent');
  if ((j.parent === null) !== (j.depth === 1) || (j.role === SUB_ROLE && j.depth !== 2)) throw refusal('agent.json: role, parent and depth do not agree');
  const added = legacy ? { parentName: null, run: null, kind: null } : addedFields(j);
  return { model: j.model, permissionMode: j.permissionMode, rc: j.rc, role: j.role, parent: j.parent, depth: j.depth, compact: compactOf(j.compact), ...added, legacy };
}

/** 0.6.0 (RES): the three fields beside the older seven; each must fit the record's role and depth (checked before this runs). */
function addedFields({ role, depth, parentName, run, kind }) {
  const named = depth === 1 ? parentName === null
    : depth === 2 ? parentName === 'orchestrator'
      : typeof parentName === 'string' && AGENT_NAME.test(parentName) && parentName !== 'orchestrator';
  if (!named) throw refusal('agent.json: invalid parentName');
  if (run !== null && !(typeof run === 'string' && RUN_ID.test(run))) throw refusal('agent.json: invalid run');
  if (role === SUB_ROLE ? kind !== null : !isKind(kind)) throw refusal('agent.json: invalid kind');
  return { parentName, run, kind };
}

/** The `compact` field of agent.json → the env to add (`null` when off); refuses anything but null or exactly { window, pct } that compactEnv accepts. */
function compactOf(c) {
  if (c === null) return null;
  if (!isPlainObject(c) || Object.keys(c).sort().join() !== 'pct,window') throw refusal('agent.json: invalid compact');
  try {
    return compactEnv(c.window, c.pct);
  } catch {
    throw refusal('agent.json: invalid compact');
  }
}

const render = (template, vars) => template.replace(/\{\{(\w+)\}\}/g, (m, k) => (Object.hasOwn(vars, k) ? vars[k] : m));

/** Runs the child with inherited stdio; resolves with its exit code (128 + signal when killed). SIGINT is left to claude. */
function runChild(spawnFn, bin, argv, env, say) {
  return new Promise((resolve) => {
    const ignore = () => {};
    const done = (code) => {
      process.off('SIGINT', ignore);
      resolve(code);
    };
    let child;
    try {
      child = spawnFn(bin, argv, { stdio: 'inherit', shell: false, env });
    } catch (err) {
      say(`cannot run claude: ${err.code ?? err.message}`);
      resolve(1);
      return;
    }
    process.on('SIGINT', ignore);
    child.once('error', (err) => {
      say(`cannot run claude: ${err.code ?? err.message}`);
      done(1);
    });
    child.once('exit', (code, signal) => done(code ?? (signal ? 128 + (os.constants.signals[signal] ?? 0) : 1)));
  });
}

/**
 * The hidden pane wrapper `nika _run-agent <key> <name>` (contract §8).
 * @param {object} ctx { env, claudeBin, commands?, stderr?, spawn? } (`commands` = the CLI's command names, for a sub-orchestrator's
 *                     deny list; `spawn` is child_process.spawn, injectable for tests)
 * 0.6.0 (RES): `ctx.resume` (a session id, from the wrapper's argv) resumes that conversation instead of starting one: no brief is read
 * or passed, and a legacy agent.json is refused.
 * @returns {Promise<number>} claude's exit code; 3 when the stored files are refused, 1 on any other failure
 */
export async function runAgent(key, name, ctx) {
  const say = (m) => (ctx.stderr ?? process.stderr).write(`nika: ${m}\n`);
  if (typeof key !== 'string' || !PROJECT_KEY.test(key) || typeof name !== 'string' || !AGENT_NAME.test(name)) {
    say('invalid project key or agent name');
    return 3;
  }
  const { resume } = ctx;
  if (resume !== undefined && !(typeof resume === 'string' && UUID.test(resume))) {
    say('invalid session id');
    return 3;
  }
  if (!ctx.claudeBin) {
    say('claude not found (add it to PATH or set NIKA_CLAUDE)');
    return 1;
  }
  const dir = reportsDir(key, ctx.env);
  const sessionId = resume ?? crypto.randomUUID();
  let brief;
  let meta;
  let guard;
  try {
    if (resume === undefined) brief = await readBrief(path.join(dir, `${name}.brief.md`));
    meta = await readAgentJson(path.join(dir, `${name}.agent.json`));
    if (resume !== undefined && meta.legacy) throw refusal('agent.json is from before resume: it cannot be resumed');
    guard = render(await fs.readFile(meta.role === SUB_ROLE ? GUARD_ORCHESTRATOR : GUARD_TEMPLATE, 'utf8'), { name, reportPath: path.join(dir, `${name}.md`) });
    await writeAtomic(dir, `${name}.session`, `${sessionId}\n`);
    await writeAtomic(dir, `${name}.remote`, meta.rc ? `${meta.rc}\n` : '');
    await writeAtomic(dir, `${name}.rc`, ''); // clears the exit code of an earlier run until claude exits
    const pane = ctx.env?.TMUX_PANE;
    if (typeof pane === 'string' && PANE_ID.test(pane)) await writeAtomic(dir, `${name}.pane`, `${pane}\n`);
  } catch (err) {
    say(`${err.code ?? 'error'}: ${clean(err.message, 200) ?? 'failed'}`);
    return REFUSED.has(err.code) ? 3 : 1;
  }
  const argv = [
    resume === undefined ? '--session-id' : '--resume', sessionId, '--model', meta.model, ...permissionFlags(meta.permissionMode), '-n', name,
    ...(meta.rc ? [`--remote-control=${meta.rc}`] : []), '--append-system-prompt', guard,
    '--settings', agentSettings(dir), '--disallowedTools', ...deniedTools(meta.role, ctx.commands),
    ...(resume === undefined ? ['--', brief] : []), // a resumed conversation gets no brief, and --disallowedTools is then last
  ];
  // the inherited env, plus the two compaction variables when auto-compact is on (a new object: ctx.env itself is never written to)
  const env = ctx.env ?? process.env;
  const code = await runChild(ctx.spawn ?? nodeSpawn, ctx.claudeBin, argv, meta.compact ? { ...env, ...meta.compact } : env, say);
  // `<name>.rc` is claude's exit code, as in 0.1 (the dashboard shows it); a failed write must not hide the code itself
  await writeAtomic(dir, `${name}.rc`, `${code}\n`).catch((err) => say(`cannot record the exit code: ${err.code ?? err.message}`));
  return code;
}
