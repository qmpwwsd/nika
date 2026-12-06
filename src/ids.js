// Identifier shapes checked at every trust boundary (collectors, API, CLI, store). Reject before use, never clean up.
export const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
export const PANE_ID = /^%(?:0|[1-9]\d{0,5})$/;  // canonical (0.5.4 SF, item 11): tmux reads a `%` target by number, so a leading zero would be a second spelling of another pane
/** tmux `#{window_id}`; taken from tmux's own listing, never from a request (fit, ADR 0017). */
export const WINDOW_ID = /^@\d{1,6}$/;
/** tmux `#{window_index}` as the snapshot and the CLI show it: 1 to 6 ASCII digits (0.5.4); anything else is dropped, never cleaned up. */
export const WINDOW_INDEX = /^\d{1,6}$/;
/** Lease id and value of the window tag `@nika-fit`: 16 lowercase hex from nika's CSPRNG. */
export const FIT_NONCE = /^[0-9a-f]{16}$/;
/** 0.6.0 (RES): the run saved beside a project's orchestrator pick (`orchestratorRun`, `run` of an agent record): 16 lowercase hex from nika's CSPRNG. */
export const RUN_ID = /^[0-9a-f]{16}$/;
/** 0.6.0 (RES): the signature of one child record as the resume list showed it: 16 lowercase hex. */
export const SIG = /^[0-9a-f]{16}$/;
/** First 16 hex chars of sha256(realpath of the project dir). */
export const PROJECT_KEY = /^[a-z0-9]{16}$/;
export const AGENT_NAME = /^[a-z0-9][a-z0-9-]{0,39}$/;
/** Claude's own subagent: the `<id>` of `subagents/agent-<id>.jsonl` and `.meta.json`. No dot, no slash. The collector builds its file-name patterns from this one
 *  (src/collect/subagents.js); the page keeps a copy in public/dash-model.js and a test compares the two. */
export const SUBAGENT_ID = /^[A-Za-z0-9_-]{1,64}$/;
/** A tool-use id (a `tool_use` block's `id`, a subagent meta's `toolUseId`). Compared for equality inside the server only; never shown, never sent. */
export const TOOL_USE_ID = /^[A-Za-z0-9_-]{1,128}$/;
/** A transcript image: `<byte offset of the line>:<content block>` or `<offset>:<block>.<part>` (a part of a tool result), as the history entries name it (0.5.1, C). 15 digits keep the offset a safe integer. */
export const IMAGE_REF = /^(\d{1,15}):(\d{1,5})(?:\.(\d{1,3}))?$/;
/** nika's pane tag `@nika-agent` = `<project key>/<name>` → [key, name], or null for anything else: the tag is agent-writable and never trusted unparsed. */
export function parseAgentTag(tag) {
  const parts = String(tag).split('/');
  return parts.length === 2 && PROJECT_KEY.test(parts[0]) && AGENT_NAME.test(parts[1]) ? parts : null;
}
/** Full model id, a Claude Code alias, or either with the 1M-context suffix. The brackets are safe: the id is only ever one argv element, never a shell word. */
export const MODEL_ID = /^(?:claude-[a-z0-9-]{3,60}|opus|sonnet|haiku|fable|best|opusplan)(?:\[1m\])?$/;
/** tmux session name; never starts with `-` so it cannot be read as an option. */
export const TMUX_SESSION = /^[A-Za-z0-9_][A-Za-z0-9_-]{0,47}$/;
/** `<plugin>@<marketplace>` as Claude Code lists installed plugins. */
export const PLUGIN_NAME = /^[A-Za-z0-9._-]{1,100}@[A-Za-z0-9._-]{1,100}$/;
/** Bare name of a listed slash command or skill: no leading `/`, before any `<plugin>:` prefix. Names that miss it are skipped, not cleaned. */
export const COMMAND_NAME = /^[A-Za-z0-9][A-Za-z0-9._:-]{0,99}$/;
/**
 * 0.6.0 (PS, P2a): a user or project skill that can have a state: COMMAND_NAME without the `:` (a colon is a plugin namespace, and plugin
 * skills take no state). For a user or project skill, its folder name (the key, 0.6.0 PS P2AF).
 */
export const SKILL_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/;
/** 0.6.0 (PS, P2a): the states nika stores, Claude's own values (`skillOverrides`, `enabledPlugins`); an absent name is Not set (Settings) or Use Settings (a project). */
export const SKILL_STATES = ['on', 'name-only', 'user-invocable-only', 'off'];
export const PLUGIN_STATES = ['on', 'off'];
const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
/** 0.6.0 (PS, P2a): a copy of `list` A to Z without regard to case, then by code unit: the order of sortIds in public/plugin-view.js (a test compares them). */
export function sortIds(list) {
  return [...list].sort((a, b) => cmp(a.toLowerCase(), b.toLowerCase()) || cmp(a, b));
}
/** Remote Control session-name prefix. */
export const RC_PREFIX = /^[a-z0-9][a-z0-9-]{0,19}$/;
/** Full Remote Control session name: `<prefix>-<agent name>` or the orchestrator's session name, lower-cased. */
export const RC_NAME = /^[a-z0-9][a-z0-9-]{0,63}$/;
/** Named keys `POST /api/app/pane/:id/keys` may send; everything else is refused. */
export const KEY_NAME = new Set([
  'Enter', 'Escape', 'Tab', 'BTab', 'Up', 'Down', 'Left', 'Right', 'Home', 'End', 'PPage', 'NPage', 'BSpace', 'DC',
  'C-c', 'C-u', 'C-k', 'C-a', 'C-e', 'C-l', 'C-r', 'C-w',
  // scroll (0.5, W3, T39): src/scroll.js sends them. KEY_NAME is also the keys route's list, so that route accepts them too (harmless keys:
  // Claude's full-screen view jumps to its top or bottom).
  'C-Home', 'C-End',
]);
/** `#{pane_current_command}` of a pane running Claude Code: `claude`, `node`, or (native builds) its version, e.g. 2.1.319. */
export const CLAUDE_COMMAND = /^(?:claude|node|\d+\.\d+\.\d+[\w.+-]*)$/;
/** `default` = no `--permission-mode` flag; `bypassPermissions` is never accepted (T4). */
export const PERMISSION_MODES = ['default', 'manual', 'acceptEdits', 'plan', 'auto', 'dontAsk'];
export const PANE_PLACEMENTS = ['beside', 'under-last'];
/** The Fit mode setting (0.5.4, P2): `auto` is today's Fit, `fill` always sizes the window to the panel, `terminal` never resizes it, `off` holds nothing. The default is the first. */
export const FIT_MODES = ['auto', 'fill', 'terminal', 'off'];
/** The labels a spawned agent can carry (0.5, W9), in the order the spawn sheet lists them. The page keeps a copy in public/dash-model.js and a test compares the two. */
export const KINDS = ['coder', 'reviewer', 'tester', 'designer', 'scout', 'writer', 'agent'];

/** A path segment as a value of the given shape (the raw and the percent-decoded form are tried: `%5` or `%255`), else null (0.5.4: moved here from api-app.js, same code). */
export function segment(raw, shape) {
  const candidates = [raw];
  try {
    candidates.unshift(decodeURIComponent(raw));
  } catch {
    // not a valid escape sequence: the raw form is all there is
  }
  return candidates.find((c) => shape.test(c)) ?? null;
}
