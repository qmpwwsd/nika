// Local HTTP server. Binds 127.0.0.1 only (cli.js); every request is checked against the Host allow-list.
import http from 'node:http';
import fs from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { collect } from './model.js';
import { readHidden, hiddenGeneration } from './hidden.js';
import { parseSince, DEFAULT_SINCE } from './config.js';
import { focusPane, readReport } from './actions.js';
import { displayPath } from './paths.js';

const PUBLIC_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'public');
const STATIC = new Map([
  ['/', ['index.html', 'text/html; charset=utf-8']],
  ['/app.js', ['app.js', 'text/javascript; charset=utf-8']],
  ['/app.css', ['app.css', 'text/css; charset=utf-8']],
  ['/tokens.css', ['tokens.css', 'text/css; charset=utf-8']],
  ['/dom.js', ['dom.js', 'text/javascript; charset=utf-8']],
  ['/api.js', ['api.js', 'text/javascript; charset=utf-8']],
  ['/ui.js', ['ui.js', 'text/javascript; charset=utf-8']],
  ['/project.js', ['project.js', 'text/javascript; charset=utf-8']],
  ['/settings.js', ['settings.js', 'text/javascript; charset=utf-8']],
  ['/session.html', ['session.html', 'text/html; charset=utf-8']],
  ['/session.js', ['session.js', 'text/javascript; charset=utf-8']],
  ['/session.css', ['session.css', 'text/css; charset=utf-8']],
  ['/mirror-render.js', ['mirror-render.js', 'text/javascript; charset=utf-8']],
  ['/draft-sync.js', ['draft-sync.js', 'text/javascript; charset=utf-8']],
  ['/fit-ui.js', ['fit-ui.js', 'text/javascript; charset=utf-8']],
  ['/scroll.js', ['scroll.js', 'text/javascript; charset=utf-8']],
  ['/glide.js', ['glide.js', 'text/javascript; charset=utf-8']],
  ['/crop.js', ['crop.js', 'text/javascript; charset=utf-8']],
  ['/image-viewer.js', ['image-viewer.js', 'text/javascript; charset=utf-8']],
  ['/attach.js', ['attach.js', 'text/javascript; charset=utf-8']],
  ['/dialog-form.js', ['dialog-form.js', 'text/javascript; charset=utf-8']],
  ['/survey-panel.js', ['survey-panel.js', 'text/javascript; charset=utf-8']],
  ['/modes.js', ['modes.js', 'text/javascript; charset=utf-8']],
  ['/quick-actions.js', ['quick-actions.js', 'text/javascript; charset=utf-8']],
  ['/models-ui.js', ['models-ui.js', 'text/javascript; charset=utf-8']],
  ['/end-dialog.js', ['end-dialog.js', 'text/javascript; charset=utf-8']],
  ['/palette.js', ['palette.js', 'text/javascript; charset=utf-8']],
  ['/shortcuts.js', ['shortcuts.js', 'text/javascript; charset=utf-8']],
  ['/app-copy.js', ['app-copy.js', 'text/javascript; charset=utf-8']],
  ['/dash-model.js', ['dash-model.js', 'text/javascript; charset=utf-8']],
  ['/plugin-view.js', ['plugin-view.js', 'text/javascript; charset=utf-8']],
  ['/ps-view.js', ['ps-view.js', 'text/javascript; charset=utf-8']],
  ['/ps.js', ['ps.js', 'text/javascript; charset=utf-8']],
  ['/save-view.js', ['save-view.js', 'text/javascript; charset=utf-8']],
  ['/nav.js', ['nav.js', 'text/javascript; charset=utf-8']],
  ['/side.js', ['side.js', 'text/javascript; charset=utf-8']],
  ['/side.css', ['side.css', 'text/css; charset=utf-8']],
  ['/side-rail.css', ['side-rail.css', 'text/css; charset=utf-8']],
  ['/ctx.js', ['ctx.js', 'text/javascript; charset=utf-8']],
  ['/removed.js', ['removed.js', 'text/javascript; charset=utf-8']],
  ['/favicon.svg', ['favicon.svg', 'image/svg+xml']],
]);
// 0.6.0 (NAV): the rail stylesheet link of index.html and session.html, each exactly once (design-060-nav 3.4)
const RAIL_OFF = 'media="(max-width: 900px)" id="side-rail"';
const RAIL_ON = 'media="all" id="side-rail"';
const CSP = [
  "default-src 'self'",
  "script-src 'self'",
  "style-src 'self'",
  "img-src 'self' data:",
  "connect-src 'self'",
  "frame-ancestors 'none'",
  "base-uri 'none'",
  "form-action 'none'",
].join('; ');
const SNAPSHOT_TTL_MS = 1500;
const BODY_LIMIT = 1024;
const SINCE_CACHE_MAX = 16;

export function send(res, status, body, type = 'text/plain; charset=utf-8', extra = {}) {
  res.writeHead(status, {
    'Content-Type': type,
    'Content-Security-Policy': CSP,
    'X-Content-Type-Options': 'nosniff',
    'X-Frame-Options': 'DENY',
    'Referrer-Policy': 'no-referrer',
    'Cross-Origin-Resource-Policy': 'same-origin',
    'Cross-Origin-Opener-Policy': 'same-origin',
    'Cache-Control': 'no-store',
    ...extra,
  });
  res.end(body);
}

export const json = (res, status, obj) => send(res, status, JSON.stringify(obj), 'application/json; charset=utf-8');

function sameToken(given, token) {
  const a = Buffer.from(String(given ?? ''));
  const b = Buffer.from(token);
  return a.length === b.length && crypto.timingSafeEqual(a, b);
}

/** Body as text, or null when it exceeds `limit` bytes (the rest is drained; a flood is cut off at 64 x limit). */
export function readBody(req, limit) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    let tooLarge = false;
    req.on('data', (c) => {
      size += c.length;
      if (size > limit) {
        tooLarge = true;
        if (size > limit * 64) req.destroy();
        return;
      }
      chunks.push(c);
    });
    req.on('end', () => resolve(tooLarge ? null : Buffer.concat(chunks).toString('utf8')));
    req.on('close', () => resolve(tooLarge ? null : Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

// 0.6.0 (FU-5): the app tier's /api/agents gives each session `folder`, its cleaned cwd with the home folder shown as ~ (null without a cwd),
// so the session page can say where a session outside tmux runs without learning the home folder. The browser tier never gets it (rule 10).
// New objects: the snapshot collect() returned is left as it is. `home` undefined: displayPath's own default.
const withFolders = (snap, home) => ({ ...snap, groups: snap.groups.map((g) => ({ ...g, agents: g.agents.map((a) => ({ ...a, folder: displayPath(a.cwd, home) })) })) });

/**
 * @param {object} o
 * @param {object} o.config   defaultConfig() shape
 * @param {Function} o.exec   execFile wrapper (src/exec.js)
 * @param {string} o.token    per-process random token required by state-changing routes
 * @param {Function} [o.now]  clock
 * @param {string} o.version
 * @param {Function|null} [o.app]  app tier only: (req, res, url, port) => Promise<boolean>, mounted on /api/app/*
 * @param {string} [o.home]  the home folder that `folder` shows as ~ (app tier only); unset means the one default in src/paths.js; tests pass a fixture folder
 * @param {Function|null} [o.pageSide]  app tier only (0.6.0 (NAV)): async () => 'full' | 'rail', the saved sidebar; while it is 'rail' the two pages
 *   are sent with the rail stylesheet applied (design-060-nav 3.4). The browser tier passes none and reads nothing.
 */
export function createServer({ config, exec, token, now = Date.now, version, app = null, pageSide = null, home }) {
  const collectorCache = {};
  const snapshots = new Map();
  const staticCache = new Map();

  async function snapshot(since) {
    const t = now();
    // read before the collect: a Remove or an Undo that finishes meanwhile moves the counter on, so this entry is a miss for the next request (0.5.4, design-053-rm 4.5)
    const gen = hiddenGeneration();
    const hit = snapshots.get(since);
    if (hit && hit.gen === gen && t - hit.at < SNAPSHOT_TTL_MS) return hit.promise;
    if (snapshots.size >= SINCE_CACHE_MAX) snapshots.clear();
    // what the user removed from the lists in the app (0.5.4; both tiers); a config without env reads no file (readHidden)
    const promise = (async () => {
      const hidden = await readHidden(config.env, t);
      const snap = (await collect({ config, exec, now: t, sinceMs: parseSince(since), since, cache: collectorCache, hidden, typed: app !== null })).snapshot; // typed: the app tier only (0.5.4, AC)
      return app === null ? snap : withFolders(snap, home);
    })();
    snapshots.set(since, { at: t, gen, promise });
    promise.catch(() => snapshots.delete(since));
    return promise;
  }

  /** The saved sidebar state; a failed read is the default, full. */
  async function savedSide() {
    try {
      return await pageSide();
    } catch {
      return 'full';
    }
  }

  async function serveStatic(res, [file, type]) {
    let body = staticCache.get(file);
    if (body === undefined) {
      try {
        body = await fs.readFile(path.join(PUBLIC_DIR, file), file.endsWith('.html') ? 'utf8' : undefined);
      } catch {
        return send(res, 500, 'missing asset');
      }
      if (file === 'index.html') body = body.replace('__NIKA_TOKEN__', token);
      staticCache.set(file, body);
    }
    // 0.6.0 (NAV): one fixed attribute value for another, on a copy; the cache keeps the file as it is
    if (pageSide && (file === 'index.html' || file === 'session.html') && await savedSide() === 'rail') body = body.replace(RAIL_OFF, RAIL_ON);
    return send(res, 200, body, type, { 'Cache-Control': 'no-cache' });
  }

  async function handleFocus(req, res, origins) {
    if (!sameToken(req.headers['x-nika-token'], token)) return json(res, 403, { error: 'missing or wrong token' });
    const origin = req.headers.origin;
    if (origin !== undefined && !origins.has(origin)) return json(res, 403, { error: 'cross-origin request refused' });
    const site = req.headers['sec-fetch-site'];
    if (site !== undefined && site !== 'same-origin' && site !== 'none') return json(res, 403, { error: 'cross-site request refused' });
    const type = String(req.headers['content-type'] ?? '').split(';')[0].trim().toLowerCase();
    if (type !== 'application/json') return json(res, 415, { error: 'content-type must be application/json' });
    const raw = await readBody(req, BODY_LIMIT);
    if (raw === null) return json(res, 413, { error: 'body too large' });
    let body;
    try {
      body = JSON.parse(raw);
    } catch {
      return json(res, 400, { error: 'invalid JSON' });
    }
    const r = await focusPane(body?.pane, exec, config.tmuxBin ?? 'tmux');
    return json(res, r.status, r.body);
  }

  const server = http.createServer(async (req, res) => {
    try {
      const port = server.address()?.port;
      const host = req.headers.host;
      if (host !== `127.0.0.1:${port}` && host !== `localhost:${port}`) return send(res, 403, 'forbidden host');
      const origins = new Set([`http://127.0.0.1:${port}`, `http://localhost:${port}`]);
      let url;
      try {
        url = new URL(req.url, `http://${host}`);
      } catch {
        return send(res, 400, 'bad url');
      }
      const p = url.pathname;

      // /api/app/* belongs to the app tier's handler (its own guard); without one it does not exist (contract §4).
      if (p === '/api/app' || p.startsWith('/api/app/')) {
        if (app && await app(req, res, url, port)) return;
        return send(res, 404, 'not found');
      }
      if (p === '/api/focus') {
        if (req.method !== 'POST') return send(res, 405, 'method not allowed', undefined, { Allow: 'POST' });
        return await handleFocus(req, res, origins);
      }
      if (req.method !== 'GET') return send(res, 405, 'method not allowed', undefined, { Allow: 'GET' });

      if (STATIC.has(p)) return await serveStatic(res, STATIC.get(p));
      if (p === '/api/health') return json(res, 200, { ok: true, version });
      if (p === '/api/agents') {
        const since = url.searchParams.get('since') ?? DEFAULT_SINCE;
        if (parseSince(since) === null) return json(res, 400, { error: 'since must be like 24h, 7d, 30d or all' });
        return json(res, 200, await snapshot(since));
      }
      const m = /^\/api\/report\/([^/]+)$/.exec(p);
      if (m) {
        const r = await readReport(m[1], config);
        return send(res, r.status, r.text);
      }
      return send(res, 404, 'not found');
    } catch (err) {
      // stderr goes to the brew services log (review F18)
      console.error(`nika: ${req.method} ${req.url?.slice(0, 200)} failed:`, err);
      if (!res.headersSent) send(res, 500, 'internal error');
      else res.destroy(err);
    }
  });
  return server;
}
