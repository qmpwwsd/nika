import { test, describe, before, after } from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { makeFixture, cleanup, fakeExec, SID, NOW, PROC_START } from './helpers.js';
import { makeWorld } from './tmux-fake.js';
import { createServer } from '../src/server.js';
import { ensureDir, writeAtomic } from '../src/fwrite.js';
import { reportsDir } from '../src/paths.js';
import { collect } from '../src/model.js';
import { readHidden } from '../src/hidden.js';
import { parseSince } from '../src/config.js';

const fx = makeFixture();
const TOKEN = 'test-token-123';
let server;
let port;
let exec;

before(async () => {
  exec = fakeExec();
  server = createServer({ config: fx.config, exec, token: TOKEN, now: () => NOW, version: '0.1.0' });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  port = server.address().port;
});
after(async () => {
  await new Promise((r) => server.close(r));
  cleanup(fx);
});

function req(method, path, { headers = {}, body } = {}) {
  return new Promise((resolve, reject) => {
    const r = http.request({ host: '127.0.0.1', port, method, path, headers: { host: `127.0.0.1:${port}`, ...headers } }, (res) => {
      let data = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { data += c; });
      res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body: data }));
    });
    r.on('error', reject);
    if (body !== undefined) r.write(body);
    r.end();
  });
}

const focus = (body, headers = {}) => req('POST', '/api/focus', {
  headers: { 'content-type': 'application/json', 'x-nika-token': TOKEN, ...headers },
  body: typeof body === 'string' ? body : JSON.stringify(body),
});

describe('static and host check', () => {
  test('(+) GET / serves the page with the token meta and a strict CSP', async () => {
    const r = await req('GET', '/');
    assert.equal(r.status, 200);
    assert.match(r.headers['content-type'], /text\/html/);
    assert.match(r.body, new RegExp(`<meta name="nika-token" content="${TOKEN}">`));
    assert.match(r.headers['content-security-policy'], /default-src 'self'/);
    assert.match(r.headers['content-security-policy'], /frame-ancestors 'none'/);
    assert.equal(r.headers['x-content-type-options'], 'nosniff');
    // F9 hardening
    assert.equal(r.headers['cross-origin-resource-policy'], 'same-origin');
    assert.equal(r.headers['cross-origin-opener-policy'], 'same-origin');
  });

  test('(+) app.js and app.css are served with their content types', async () => {
    assert.match((await req('GET', '/app.js')).headers['content-type'], /javascript/);
    assert.match((await req('GET', '/app.css')).headers['content-type'], /text\/css/);
  });

  test('(−) any other path is 404, including traversal attempts', async () => {
    assert.equal((await req('GET', '/../package.json')).status, 404);
    assert.equal((await req('GET', '/%2e%2e/package.json')).status, 404);
    assert.equal((await req('GET', '/src/server.js')).status, 404);
  });

  test('(+) localhost host header is accepted', async () => {
    assert.equal((await req('GET', '/api/health', { headers: { host: `localhost:${port}` } })).status, 200);
  });

  test('(−) foreign host header is rejected (DNS rebinding)', async () => {
    assert.equal((await req('GET', '/', { headers: { host: `evil.example:${port}` } })).status, 403);
    assert.equal((await req('GET', '/api/agents', { headers: { host: 'evil.example' } })).status, 403);
  });
});

describe('api', () => {
  test('(+) health reports version', async () => {
    const r = await req('GET', '/api/health');
    assert.deepEqual(JSON.parse(r.body), { ok: true, version: '0.1.0' });
  });

  test('(+) agents returns grouped snapshot, no-store', async () => {
    const r = await req('GET', '/api/agents?since=7d');
    assert.equal(r.status, 200);
    assert.equal(r.headers['cache-control'], 'no-store');
    const body = JSON.parse(r.body);
    assert.deepEqual(body.groups.map((g) => g.label), ['repo', 'plain']);
    assert.equal(body.since, '7d');
    assert.equal(r.headers['access-control-allow-origin'], undefined);
  });

  test('(−) agents rejects an invalid window', async () => {
    assert.equal((await req('GET', '/api/agents?since=forever')).status, 400);
  });

  test('(+) report returns the mapped report text', async () => {
    const r = await req('GET', `/api/report/${SID.busy}`);
    assert.equal(r.status, 200);
    assert.match(r.headers['content-type'], /text\/plain/);
    assert.match(r.body, /^STATUS: RUNNING 7\.1 build/);
  });

  test('(−) report: non-uuid is 400, unmapped session is 404', async () => {
    assert.equal((await req('GET', '/api/report/..%2F..%2Fetc%2Fpasswd')).status, 400);
    assert.equal((await req('GET', `/api/report/${SID.idle}`)).status, 404);
  });
});

describe('focus pane', () => {
  test('(+) valid request focuses the pane with fixed tmux argv', async () => {
    exec.calls.length = 0;
    const r = await focus({ pane: '%5' });
    assert.equal(r.status, 200);
    const tmuxCalls = exec.calls.filter((c) => c[0] === 'tmux' && !c.includes('list-panes'));
    assert.deepEqual(tmuxCalls, [
      ['tmux', 'switch-client', '-t', '%5'],
      ['tmux', 'select-window', '-t', '%5'],
      ['tmux', 'select-pane', '-t', '%5'],
    ]);
  });

  test('(+) same-origin Origin header is accepted', async () => {
    assert.equal((await focus({ pane: '%5' }, { origin: `http://127.0.0.1:${port}` })).status, 200);
  });

  test('(−) missing or wrong token is 403', async () => {
    assert.equal((await focus({ pane: '%5' }, { 'x-nika-token': '' })).status, 403);
    assert.equal((await focus({ pane: '%5' }, { 'x-nika-token': 'nope' })).status, 403);
  });

  test('(−) cross-origin Origin is 403', async () => {
    assert.equal((await focus({ pane: '%5' }, { origin: 'http://evil.example' })).status, 403);
  });

  test('(−) non-JSON content type is 415', async () => {
    assert.equal((await focus('pane=%5', { 'content-type': 'application/x-www-form-urlencoded' })).status, 415);
  });

  test('(−) malformed pane id is 400 and never reaches tmux', async () => {
    exec.calls.length = 0;
    for (const pane of [';ls', '%5;ls', '5', '', '%', '%-1']) {
      assert.equal((await focus({ pane })).status, 400, pane);
    }
    assert.equal((await focus('{bad json')).status, 400);
    assert.equal(exec.calls.length, 0);
  });

  test('(−) unknown pane is 404', async () => {
    assert.equal((await focus({ pane: '%999' })).status, 404);
  });

  test('(−) oversized body is 413; wrong method is 405', async () => {
    assert.equal((await focus(JSON.stringify({ pane: '%5', pad: 'x'.repeat(5000) }))).status, 413);
    assert.equal((await req('GET', '/api/focus')).status, 405);
  });
});

describe('browser tier: /api/app is not mounted', () => {
  const PATHS = ['/api/app', '/api/app/', '/api/app/me', '/api/app/projects', '/api/app/settings', '/api/app/spawn', '/api/app/pane/%256/keys', '/api/app/pane/%251/attachments', '/api/app/pane/%251/kept-draft', '/api/app/rules/apply', '/api/app/window',
    `/api/app/session/${SID.busy}/history`, `/api/app/session/${SID.busy}/subagents/aaa111/history`];

  test('(−) every /api/app path is 404 for GET, POST, PUT and DELETE, with or without an X-Nika-App header', async () => {
    for (const p of PATHS) {
      for (const method of ['GET', 'POST', 'PUT', 'DELETE']) {
        for (const headers of [{}, { 'x-nika-app': 'anything', 'content-type': 'application/json' }]) {
          const r = await req(method, p, method === 'GET' ? { headers } : { headers: { ...headers, 'content-length': '2' }, body: '{}' });
          assert.equal(r.status, 404, `${method} ${p}`);
          assert.equal(r.body, 'not found');
        }
      }
    }
  });

  // 0.6.0 (PS, P2a): the plugin and skill routes exist on the app tier only
  test('(\u2212) the plugin and skill routes of 0.6.0 are 404 here for GET, POST and PUT, with or without an X-Nika-App header', async () => {
    const key = '0123456789abcdef';
    const paths = ['/api/app/settings/item', `/api/app/projects/${key}/item`, '/api/app/plugins/installed', '/api/app/plugins/info?name=alpha%40market',
      '/api/app/skills', `/api/app/skills?project=${key}`, '/api/app/skills/info?name=p-skill', `/api/app/projects/${key}/skills/preview`, `/api/app/projects/${key}/skills/apply`];
    for (const p of paths) {
      for (const method of ['GET', 'POST', 'PUT']) {
        for (const headers of [{}, { 'x-nika-app': 'anything', 'content-type': 'application/json' }]) {
          const r = await req(method, p, method === 'GET' ? { headers } : { headers: { ...headers, 'content-length': '2' }, body: '{}' });
          assert.equal(r.status, 404, `${method} ${p}`);
          assert.equal(r.body, 'not found');
        }
      }
    }
  });

  test('(+) the 0.1 routes are unchanged next to it', async () => {
    assert.equal((await req('GET', '/api/health')).status, 200);
    assert.equal((await req('GET', '/api/agents?since=7d')).status, 200);
    assert.equal((await req('GET', '/api/focus')).status, 405);
    assert.equal((await req('POST', '/api/unknown', { headers: { 'content-type': 'application/json' }, body: '{}' })).status, 405);
    assert.equal((await req('GET', '/api/application')).status, 404);
    assert.equal((await focus({ pane: '%5' })).status, 200);
  });
});

describe('app tier: the injected handler owns /api/app/*', () => {
  const seen = [];
  let appServer;
  let appPort;
  before(async () => {
    const app = async (rq, rs, url, p) => {
      seen.push([rq.method, url.pathname, p]);
      if (url.pathname === '/api/app/claimed') {
        rs.writeHead(200, { 'Content-Type': 'text/plain' });
        rs.end('from app');
        return true;
      }
      return false;
    };
    appServer = createServer({ config: fx.config, exec: fakeExec(), token: TOKEN, now: () => NOW, version: '0.2.0', app });
    await new Promise((r) => appServer.listen(0, '127.0.0.1', r));
    appPort = appServer.address().port;
  });
  after(() => new Promise((r) => appServer.close(r)));
  const at = (method, p, headers = {}) => new Promise((resolve, reject) => {
    const r = http.request({ host: '127.0.0.1', port: appPort, method, path: p, headers: { host: `127.0.0.1:${appPort}`, ...headers } }, (res) => {
      let data = '';
      res.on('data', (c) => { data += c; });
      res.on('end', () => resolve({ status: res.statusCode, body: data }));
    });
    r.on('error', reject);
    r.end();
  });

  test('(+) a claimed request is answered by the handler, which gets the request, url and listening port', async () => {
    seen.length = 0;
    const r = await at('POST', '/api/app/claimed');
    assert.deepEqual([r.status, r.body], [200, 'from app']);
    assert.deepEqual(seen, [['POST', '/api/app/claimed', appPort]]);
  });

  test('(−) a request the handler declines is 404; paths outside /api/app never reach it', async () => {
    seen.length = 0;
    assert.equal((await at('GET', '/api/app/other')).status, 404);
    await at('GET', '/api/health');
    await at('GET', '/api/application');
    await at('GET', '//api/app/claimed');
    assert.deepEqual(seen.map((x) => x[1]), ['/api/app/other']);
  });

  test('(−) a foreign Host is refused before the handler runs', async () => {
    seen.length = 0;
    assert.equal((await at('GET', '/api/app/claimed', { host: 'evil.example' })).status, 403);
    assert.deepEqual(seen, []);
  });

  test('(+) the 0.1 routes still work on the app tier', async () => {
    assert.equal((await at('GET', '/api/health')).status, 200);
    assert.equal((await at('GET', '/')).status, 200);
  });
});

describe('/api/report finds the reports of agents nika spawned', () => {
  const DECOY = 'cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd';
  const REPORT_ID = '12121212-1212-4212-8212-121212121212';
  let w;
  let nikaServer;
  let nikaPort;
  before(async () => {
    w = await makeWorld();
    const dir = reportsDir(w.project.key, w.env);
    await ensureDir(dir);
    await writeAtomic(dir, 'builder-1.session', `${REPORT_ID}\n`);
    await writeAtomic(dir, 'builder-1.md', 'STATUS: DONE synthetic\n');
    await writeAtomic(dir, 'evil.session', `${DECOY}\n`);
    fs.writeFileSync(path.join(w.root, 'decoy.txt'), 'DECOY-CONTENT\n');
    fs.symlinkSync(path.join(w.root, 'decoy.txt'), path.join(dir, 'evil.md'));
    nikaServer = createServer({ config: { ...fx.config, env: w.env }, exec: fakeExec(), token: TOKEN, now: () => NOW, version: '0.2.0' });
    await new Promise((r) => nikaServer.listen(0, '127.0.0.1', r));
    nikaPort = nikaServer.address().port;
  });
  after(async () => {
    await new Promise((r) => nikaServer.close(r));
    w.cleanup();
  });
  const at = (id, p = nikaPort) => new Promise((resolve, reject) => {
    http.get({ host: '127.0.0.1', port: p, path: `/api/report/${id}`, headers: { host: `127.0.0.1:${p}` } }, (res) => {
      let data = '';
      res.on('data', (c) => { data += c; });
      res.on('end', () => resolve({ status: res.statusCode, body: data }));
    }).on('error', reject);
  });

  test('(+) a report in nika\'s per-project reports dir is served', async () => {
    const r = await at(REPORT_ID);
    assert.equal(r.status, 200);
    assert.match(r.body, /^STATUS: DONE synthetic/);
  });

  test('(−) a symlinked report there is never opened; a server without the registry env does not see the dir', async () => {
    const evil = await at(DECOY);
    assert.equal(evil.status, 404);
    assert.equal(evil.body.includes('DECOY-CONTENT'), false);
    assert.equal((await at(REPORT_ID, port)).status, 404); // the shared 0.1 test server has no env
  });
});

describe('context on the browser tier (0.4 O5, R3)', () => {
  // a server with the env (so it reads nika's config.json through loadConfig) over a fixture whose busy session has usage numbers
  const fx2 = makeFixture();
  const cfg = path.join(fx2.root, 'cfg');
  let srv;
  let p2;
  before(async () => {
    const slug = fx2.wt.replace(/[^A-Za-z0-9]/g, '-');
    fs.appendFileSync(path.join(fx2.claudeDir, 'projects', slug, `${SID.busy}.jsonl`), `${JSON.stringify({
      type: 'assistant', message: { model: 'claude-sonnet-5-5', usage: { input_tokens: 700, cache_read_input_tokens: 200, cache_creation_input_tokens: 100, output_tokens: 5 } },
    })}\n`);
    fs.mkdirSync(path.join(cfg, 'nika'), { recursive: true });
    fs.writeFileSync(path.join(cfg, 'nika', 'config.json'), JSON.stringify({ compaction: { enabled: true, pct: 50, window: 200000 } }), { mode: 0o600 });
    srv = createServer({ config: { ...fx2.config, env: { NIKA_CONFIG_DIR: cfg } }, exec: fakeExec(), token: TOKEN, now: () => NOW, version: '0.1.0' });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    p2 = srv.address().port;
  });
  after(async () => {
    await new Promise((r) => srv.close(r));
    cleanup(fx2);
  });
  const agents = async () => {
    const res = await fetch(`http://127.0.0.1:${p2}/api/agents?since=7d`);
    const body = await res.json();
    return body.groups.flatMap((g) => g.agents);
  };

  test('(+) /api/agents carries context numbers per session, measured against the setting nika reads from its own config.json', async () => {
    const a = (await agents()).find((x) => x.id === SID.busy);
    assert.deepEqual(a.context, { tokens: 1000, window: 200000, compactAt: null, pct: 0.5, compaction: 'none' });
  });

  test('(−) a session without usage has context null, and no usage field, model id or text of the transcript is added beside it', async () => {
    const list = await agents();
    assert.equal(list.find((x) => x.id === SID.idle).context, null);
    const raw = JSON.stringify(list);
    assert.equal(/input_tokens|cache_read|cache_creation|output_tokens|"usage"/.test(raw), false);
    assert.equal(raw.includes('synthetic prompt'), false);
  });
});

// 0.5.4 (AC, test 4): the word `typed` exists on the app tier only. The same live session, in a claude pane without a nika role, reads
// `typed` through a server with the app handler mounted and `none` through the browser tier's server.
describe('typed compaction word per tier (0.5.4, AC test 4)', () => {
  const fx5 = makeFixture();
  const servers = [];
  const ports = {};
  before(async () => {
    const slug = (d) => d.replace(/[^A-Za-z0-9]/g, '-');
    const line = `${JSON.stringify({ type: 'assistant', message: { model: 'claude-sonnet-5-5', usage: { input_tokens: 312000, output_tokens: 5 } } })}\n`;
    // idle: live in a claude pane (%6); busy: live in a shell pane (%5); dead: an ended session
    for (const [dir, id] of [[fx5.repo, SID.idle], [fx5.wt, SID.busy], [fx5.repo, SID.dead]]) fs.appendFileSync(path.join(fx5.claudeDir, 'projects', slug(dir), `${id}.jsonl`), line);
    for (const [name, app] of [['app', async () => false], ['browser', null]]) {
      const srv = createServer({ config: fx5.config, exec: fakeExec(), token: TOKEN, now: () => NOW, version: '0.2.0', app });
      await new Promise((r) => srv.listen(0, '127.0.0.1', r));
      servers.push(srv);
      ports[name] = srv.address().port;
    }
  });
  after(async () => {
    await Promise.all(servers.map((srv) => new Promise((r) => srv.close(r))));
    cleanup(fx5);
  });
  const row = async (name, id) => {
    const body = await (await fetch(`http://127.0.0.1:${ports[name]}/api/agents?since=7d`)).json();
    return body.groups.flatMap((g) => g.agents).find((x) => x.id === id);
  };

  test('(+) the app tier\'s /api/agents row of a live session in a claude pane reads typed, with the point', async () => {
    const a = await row('app', SID.idle);
    assert.deepEqual(a.context, { tokens: 312000, window: 400000, compactAt: 320000, pct: 78, compaction: 'typed' });
  });

  test('(\u2212) the browser tier\'s row of the same session reads none with no point; a shell pane and an ended session read none on the app tier', async () => {
    const a = await row('browser', SID.idle);
    assert.deepEqual(a.context, { tokens: 312000, window: 400000, compactAt: null, pct: 78, compaction: 'none' });
    for (const id of [SID.busy, SID.dead]) assert.deepEqual((await row('app', id)).context, { tokens: 312000, window: 400000, compactAt: null, pct: 78, compaction: 'none' }, id);
  });
});

describe('browser tier: a Claude `shell` status reads as Working (0.4 fix)', () => {
  // the registry status `shell`: the turn is over and a background shell still runs; Claude lists it as Working, so it is not "needs you"
  const fx3 = makeFixture();
  const SHELL = 'dededede-dede-4ede-8ede-dededededede';
  const WAIT = 'efefefef-efef-4fef-8fef-efefefefefef';
  let srv;
  let p3;
  before(async () => {
    const reg = (pid, sessionId, status) => fs.writeFileSync(path.join(fx3.claudeDir, 'sessions', `${pid}.json`), JSON.stringify({
      pid, sessionId, cwd: fx3.plain, status, procStart: 'Sat Nov  7 18:57:14 2026', updatedAt: NOW,
    }));
    reg(115, SHELL, 'shell');
    reg(116, WAIT, 'waiting');
    const ps = [101, 102, 115, 116].map((p) => `  ${p} Sat Nov  7 18:57:14 2026`);
    srv = createServer({ config: fx3.config, exec: fakeExec({ psLines: ps }), token: TOKEN, now: () => NOW, version: '0.1.0' });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    p3 = srv.address().port;
  });
  after(async () => {
    await new Promise((r) => srv.close(r));
    cleanup(fx3);
  });
  const snap = async () => (await fetch(`http://127.0.0.1:${p3}/api/agents?since=7d`)).json();

  test('(+) /api/agents: the shell session is busy with no attention, and the counts do not call it other', async () => {
    const body = await snap();
    const a = body.groups.flatMap((g) => g.agents).find((x) => x.id === SHELL);
    assert.equal(a.state, 'busy');
    assert.equal(a.attention, null);
    assert.deepEqual([body.counts.busy, body.counts.other], [2, 1], 'the fixture busy session and the shell one are busy; only waiting is other');
  });

  test('(−) /api/agents: a waiting session still needs you', async () => {
    const a = (await snap()).groups.flatMap((g) => g.agents).find((x) => x.id === WAIT);
    assert.equal(a.state, 'waiting');
    assert.equal(a.attention, 'waiting');
  });
});

describe('labels on the browser tier (0.5, W9)', () => {
  // the same snapshot as the app tier: the label is a noun fixed for the agent's life, not sensitive, so :3335 carries it too
  const fx4 = makeFixture();
  const KEY = '0123456789abcdef';
  const tag = (pane, role, kind) => `${pane}\twork\t1\t[${pane}] n\tnode\t${role}\t${KEY}/x\t1\t\t0\t${kind}`;
  let srv;
  let p4;
  before(async () => {
    srv = createServer({ config: fx4.config, exec: fakeExec({ tmuxLines: [tag('%5', 'agent', 'coder'), tag('%6', 'sub-orchestrator', '')] }), token: TOKEN, now: () => NOW, version: '0.1.0' });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    p4 = srv.address().port;
  });
  after(async () => {
    await new Promise((r) => srv.close(r));
    cleanup(fx4);
  });
  const agents = async () => (await (await fetch(`http://127.0.0.1:${p4}/api/agents?since=7d`)).json()).groups.flatMap((g) => g.agents);

  test('(+) /api/agents carries label on an agent, on a sub-orchestrator and on each subagent', async () => {
    const list = await agents();
    const busy = list.find((x) => x.id === SID.busy);
    assert.equal(busy.label, 'coder');
    assert.equal(list.find((x) => x.id === SID.idle).label, 'sub-orchestrator');
    assert.deepEqual(busy.subagents.map((s) => [s.type, s.label]), [['general-purpose', 'agent'], ['Explore', 'scout']]);
  });

  test('(−) an ended session has label null, and the raw kind tag is not part of the snapshot', async () => {
    const list = await agents();
    assert.equal(list.find((x) => x.id === SID.ended).label, null);
    assert.equal(JSON.stringify(list).includes('nika-kind'), false);
    for (const a of list) assert.equal(Object.hasOwn(a, 'kind'), false);
  });
});

// 0.6.0 (FU-5): the app tier's /api/agents adds `folder` to each session (its cleaned cwd, the home folder shown as ~) so the session page
// can say where a session outside tmux runs; the browser tier's answer stays exactly what collect() gives (rule 10). The fixture root
// stands in for the home folder, so no real home path is used.
describe('folder on the app tier only (0.6.0, FU-5)', () => {
  const fx6 = makeFixture();
  const NOCWD = 'abababab-abab-4bab-8bab-abababababab';
  const ODD = 'cdcdcdcd-cdcd-4dcd-8dcd-cdcdcdcdcdcd';
  const servers = [];
  const ports = {};
  let exec6;
  before(async () => {
    const reg = (pid, o) => fs.writeFileSync(path.join(fx6.claudeDir, 'sessions', `${pid}.json`), JSON.stringify({ pid, kind: 'interactive', procStart: PROC_START, startedAt: NOW - 60_000, updatedAt: NOW, status: 'idle', ...o }));
    reg(121, { sessionId: NOCWD }); // a live session whose registry entry has no cwd (and no transcript)
    reg(122, { sessionId: ODD, cwd: `${fx6.root}/plain\u001b[31m<b>x</b>\u0007` }); // escapes and controls are cleaned, markup stays text
    exec6 = () => fakeExec({ psLines: [101, 102, 104, 121, 122].map((p) => `  ${p} ${PROC_START}`) });
    const make = [['app', async () => false, fx6.root], ['sibling', async () => false, `${fx6.root.slice(0, -1)}`], ['browser', null, fx6.root]];
    for (const [name, app, home] of make) {
      const srv = createServer({ config: fx6.config, exec: exec6(), token: TOKEN, now: () => NOW, version: '0.6.0', app, home });
      await new Promise((r) => srv.listen(0, '127.0.0.1', r));
      servers.push(srv);
      ports[name] = srv.address().port;
    }
  });
  after(async () => {
    await Promise.all(servers.map((srv) => new Promise((r) => srv.close(r))));
    cleanup(fx6);
  });
  const raw = async (name) => (await fetch(`http://127.0.0.1:${ports[name]}/api/agents?since=7d`)).text();
  const rows = async (name) => JSON.parse(await raw(name)).groups.flatMap((g) => g.agents);
  const byId = (list, id) => list.find((x) => x.id === id);

  test('(+) the app tier adds folder to every session: the cwd with the home folder shown as ~', async () => {
    const list = await rows('app');
    assert.ok(list.length >= 5);
    for (const a of list) assert.equal(Object.hasOwn(a, 'folder'), true, a.id);
    assert.equal(byId(list, SID.idle).folder, '~/repo');
    assert.equal(byId(list, SID.busy).folder, '~/repo-wt');
    assert.equal(byId(list, SID.idle).cwd, fx6.repo, 'the cwd itself is unchanged');
  });

  test('(+) the folder is cleaned like every display string: escapes and controls go, markup stays plain text', async () => {
    assert.equal(byId(await rows('app'), ODD).folder, '~/plain<b>x</b>');
  });

  test('(\u2212) a session with no cwd has folder null', async () => {
    const a = byId(await rows('app'), NOCWD);
    assert.ok(a, 'the session is listed');
    assert.equal(a.cwd, null);
    assert.equal(a.folder, null);
  });

  test('(\u2212) a home that is only a prefix of the folder name shortens nothing (<home>x/y stays)', async () => {
    const list = await rows('sibling');
    assert.equal(byId(list, SID.idle).folder, fx6.repo);
    assert.equal(byId(list, SID.busy).folder, fx6.wt);
  });

  test('(\u2212) the browser tier answer is byte-identical to collect()\'s snapshot, as before 0.6.0: no folder key anywhere', async () => {
    const body = await raw('browser');
    const want = (await collect({ config: fx6.config, exec: exec6(), now: NOW, sinceMs: parseSince('7d'), since: '7d', cache: {}, hidden: await readHidden(fx6.config.env, NOW), typed: false })).snapshot;
    assert.equal(body, JSON.stringify(want));
    assert.equal(body.includes('"folder"'), false);
    for (const a of await rows('browser')) assert.equal(Object.hasOwn(a, 'folder'), false, a.id);
  });

  test('(\u2212) review nit 3: server.js has no home default of its own; home goes through to displayPath, whose default is the only one', () => {
    const src = fs.readFileSync(new URL('../src/server.js', import.meta.url), 'utf8');
    assert.doesNotMatch(src, /homedir/);
    assert.doesNotMatch(src, /from 'node:os'/);
    assert.match(src, /\bhome,? \}\) \{|\bhome \}\) \{/, 'createServer takes home with no default');
    assert.match(src, /displayPath\(a\.cwd, home\)/);
  });
});

// 0.6.0 (NAV): first paint of the remembered sidebar (design-060-nav 3.4). The app tier swaps one fixed attribute value of the rail
// stylesheet link while the saved state is rail; the browser tier sends both pages exactly as the files are.
describe('first paint of the sidebar: pageSide (0.6.0 (NAV))', () => {
  const RAIL_OFF = 'media="(max-width: 900px)" id="side-rail"';
  const RAIL_ON = 'media="all" id="side-rail"';
  const file = (name) => fs.readFileSync(new URL(`../public/${name}`, import.meta.url), 'utf8');
  const PAGES = [['/', () => file('index.html').replace('__NIKA_TOKEN__', TOKEN)], ['/session.html', () => file('session.html')]];
  const started = [];
  after(() => Promise.all(started.map((s) => new Promise((r) => s.close(r)))));
  async function serve(opts) {
    const s = createServer({ config: fx.config, exec: fakeExec(), token: TOKEN, now: () => NOW, version: '0.6.0', ...opts });
    await new Promise((r) => s.listen(0, '127.0.0.1', r));
    started.push(s);
    const p = s.address().port;
    return (path) => new Promise((resolve, reject) => {
      const r = http.request({ host: '127.0.0.1', port: p, method: 'GET', path, headers: { host: `127.0.0.1:${p}` } }, (res) => {
        let data = '';
        res.setEncoding('utf8');
        res.on('data', (c) => { data += c; });
        res.on('end', () => resolve({ status: res.statusCode, headers: res.headers, body: data }));
      });
      r.on('error', reject);
      r.end();
    });
  }
  const app = async () => false; // an app handler that claims nothing: the app tier's static files are the same files

  test('(+) RAIL_OFF occurs exactly once in index.html and in session.html, and RAIL_ON in neither', () => {
    for (const name of ['index.html', 'session.html']) {
      const text = file(name);
      assert.equal(text.split(RAIL_OFF).length - 1, 1, name);
      assert.equal(text.includes(RAIL_ON), false, name);
    }
  });

  test('(+) app tier, rail: both pages carry media="all" on the rail link, and nothing else of the file changes', async () => {
    const calls = [];
    const get = await serve({ app, pageSide: async () => { calls.push(1); return 'rail'; } });
    for (const [p, want] of PAGES) {
      const r = await get(p);
      assert.equal(r.status, 200, p);
      assert.ok(r.body.includes(RAIL_ON), p);
      assert.equal(r.body.includes(RAIL_OFF), false, p);
      assert.equal(r.body, want().replace(RAIL_OFF, RAIL_ON), p);
      assert.equal(r.headers['cache-control'], 'no-cache', p);
    }
    assert.equal(calls.length, 2, 'one read per page load');
  });

  test('(+) app tier, full: both pages are byte for byte the files (index.html after its token)', async () => {
    const get = await serve({ app, pageSide: async () => 'full' });
    for (const [p, want] of PAGES) assert.equal((await get(p)).body, want(), p);
  });

  test('(-) browser tier: both pages are byte for byte the files whatever config.json says (it is never read)', async () => {
    const dir = fs.mkdtempSync(path.join(fx.root, 'nav2-cfg-'));
    const env = { NIKA_CONFIG_DIR: dir, XDG_STATE_HOME: path.join(dir, 'state') };
    fs.mkdirSync(path.join(dir, 'nika'), { recursive: true });
    fs.writeFileSync(path.join(dir, 'nika', 'config.json'), JSON.stringify({ ui: { sidebar: 'rail' } }));
    const get = await serve({ config: { ...fx.config, env } });
    for (const [p, want] of PAGES) {
      const r = await get(p);
      assert.equal(r.status, 200, p);
      assert.equal(r.body, want(), p);
      assert.equal(r.body.includes(RAIL_ON), false, p);
    }
  });

  test('(-) a pageSide answer other than rail, a rejection or a throw sends the unmodified page', async () => {
    for (const pageSide of [async () => 'evil', async () => 'RAIL', async () => null, async () => ({ toString: () => 'rail' }), async () => { throw new Error('read failed'); }, () => { throw new Error('sync'); }]) {
      const get = await serve({ app, pageSide });
      for (const [p, want] of PAGES) {
        const r = await get(p);
        assert.equal(r.status, 200, `${p} ${pageSide}`);
        assert.equal(r.body, want(), `${p} ${pageSide}`);
      }
    }
  });

  test('(-) no other file is ever rewritten or asks pageSide, also while the state is rail', async () => {
    const calls = [];
    const get = await serve({ app, pageSide: async () => { calls.push(1); return 'rail'; } });
    for (const [p, name] of [['/app.css', 'app.css'], ['/side-rail.css', 'side-rail.css'], ['/side.css', 'side.css'], ['/side.js', 'side.js'], ['/session.css', 'session.css']]) {
      const r = await get(p);
      assert.equal(r.status, 200, p);
      assert.equal(r.body, file(name), p);
    }
    assert.equal(calls.length, 0);
  });

  test('(+) the cache keeps the original: a rail answer, then a full answer, gives the file bytes again', async () => {
    let side = 'rail';
    const get = await serve({ app, pageSide: async () => side });
    for (const [p, want] of PAGES) {
      side = 'rail';
      assert.equal((await get(p)).body, want().replace(RAIL_OFF, RAIL_ON), p);
      side = 'full';
      assert.equal((await get(p)).body, want(), p);
      side = 'rail';
      assert.equal((await get(p)).body, want().replace(RAIL_OFF, RAIL_ON), p);
    }
  });

  test('(+) the STATIC map serves nav.js, side.js, side.css and side-rail.css with their content types; a query string does not change the match', async () => {
    for (const [p, type] of [['/nav.js', /^text\/javascript/], ['/side.js', /^text\/javascript/], ['/side.css', /^text\/css/], ['/side-rail.css', /^text\/css/], ['/side-rail.css?x', /^text\/css/]]) {
      const r = await req('GET', p);
      assert.equal(r.status, 200, p);
      assert.match(r.headers['content-type'], type, p);
    }
    assert.equal((await req('GET', '/side-rail.css?x')).body, file('side-rail.css'));
  });

  test('(-) unknown paths near the new files are 404', async () => {
    for (const p of ['/side-rail.css.map', '/side.css/', '/nav.mjs', '/side.js.map', '/Side.css', '/side-rail.css%00']) assert.equal((await req('GET', p)).status, 404, p);
  });

  test('(+) only the app tier passes pageSide: appio.js reads ui.sidebar through loadConfig, and cli.js starts the browser tier without it', () => {
    const appio = fs.readFileSync(new URL('../src/appio.js', import.meta.url), 'utf8');
    assert.match(appio, /createServer\(\{[^\n]*pageSide: async \(\) => \(await loadConfig\(env\)\)\.config\.ui\.sidebar[^\n]*\}\)/);
    const src = fs.readdirSync(new URL('../src/', import.meta.url), { recursive: true }).filter((f) => f.endsWith('.js'));
    const users = src.filter((f) => fs.readFileSync(new URL(`../src/${f}`, import.meta.url), 'utf8').includes('pageSide'));
    assert.deepEqual(users.sort(), ['appio.js', 'server.js']);
  });
});
