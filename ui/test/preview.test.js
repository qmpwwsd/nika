import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { CSP, createPreview, listen } from '../dev/preview.js';

const UI = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'nika-preview-'));
const servers = [];
let server;
let port;

const close = (one) =>
  new Promise((resolve) => {
    one.closeAllConnections();
    one.close(resolve);
  });

async function start(options) {
  const one = createPreview(options);
  await listen(one, 0);
  servers.push(one);
  return one;
}

before(async () => {
  server = await start();
  port = server.address().port;
});
after(async () => {
  await Promise.all(servers.map(close));
  fs.rmSync(tmp, { recursive: true, force: true });
});

/** One request with the path sent as it is; `fetch` would tidy a `..` away before sending. */
function get(target, { method = 'GET', host, on = port } = {}) {
  return new Promise((resolve, reject) => {
    const headers = host === undefined ? {} : { host };
    // Left to itself, the client would put its own Host in the place of an empty one.
    const options = { host: '127.0.0.1', port: on, path: target, method, headers, setHost: host === undefined };
    const request = http.request(options, (response) => {
      const chunks = [];
      response.on('data', (chunk) => chunks.push(chunk));
      response.on('end', () =>
        resolve({ status: response.statusCode, headers: response.headers, body: Buffer.concat(chunks).toString() }),
      );
    });
    request.on('error', reject);
    request.end();
  });
}

const file = (...parts) => fs.readFileSync(path.join(UI, ...parts), 'utf8');

test('(+) preview serves the page with the CSP', async () => {
  assert.equal(server.address().address, '127.0.0.1');
  for (const target of ['/', '/index.html', '/?scenario=many']) {
    const answer = await get(target);
    assert.equal(answer.status, 200, target);
    assert.equal(answer.body, file('dev', 'index.html'));
    assert.equal(answer.headers['content-security-policy'], CSP);
    assert.equal(answer.headers['cache-control'], 'no-store');
    assert.match(answer.headers['content-type'], /^text\/html/);
  }
});

test('(+) /dev/ is ui/dev and everything else ui/src, with its type', async () => {
  const cases = [
    ['/dev/main.js', ['dev', 'main.js'], /^text\/javascript/],
    ['/dev/dev.css', ['dev', 'dev.css'], /^text\/css/],
    ['/app/boot.js', ['src', 'app', 'boot.js'], /^text\/javascript/],
    ['/styles/index.css', ['src', 'styles', 'index.css'], /^text\/css/],
    ['/fonts/inter.woff2', ['src', 'fonts', 'inter.woff2'], /^font\/woff2$/],
    ['/fonts/jetbrains-mono.ttf', ['src', 'fonts', 'jetbrains-mono.ttf'], /^font\/ttf$/],
  ];
  for (const [target, parts, type] of cases) {
    const answer = await get(target, { host: `localhost:${port}` });
    assert.equal(answer.status, 200, target);
    assert.equal(answer.body, file(...parts));
    assert.match(answer.headers['content-type'], type);
  }
});

test('(+) every module and sheet the page asks for is served', async () => {
  const asked = new Set();
  const queue = ['/dev/main.js', '/styles/index.css', '/dev/dev.css'];
  while (queue.length > 0) {
    const target = queue.pop();
    if (asked.has(target)) continue;
    asked.add(target);
    const answer = await get(target);
    assert.equal(answer.status, 200, target);
    for (const [, spec] of answer.body.matchAll(/^(?:import|export)\b[^'\n]*?\bfrom '([^'\n]+)';/gm)) {
      queue.push(new URL(spec, `http://localhost${target}`).pathname);
    }
  }
  for (const target of ['/app/boot.js', '/app/frame.js', '/shared/router.js', '/dev/fixtures.gen.js']) {
    assert.ok(asked.has(target), target);
  }
});

test('(−) preview refuses another Host, another method and a path outside its listing', async () => {
  for (const host of ['example.test', `127.0.0.1:${port + 1}`, '127.0.0.1', `[::1]:${port}`, '']) {
    assert.equal((await get('/', { host })).status, 403, `host "${host}"`);
  }
  for (const method of ['POST', 'PUT', 'DELETE', 'HEAD', 'OPTIONS']) {
    assert.equal((await get('/', { method })).status, 405, method);
  }
  const outside = ['/../package.json', '/dev/../../package.json', '/dev/%2e%2e/%2e%2e/package.json', '/nope.js'];
  outside.push('/app/', '/app', '//app/boot.js', '/test/scan.js', '/dev/./main.js', '/APP/boot.js', '/__proto__');
  for (const target of outside) {
    const answer = await get(target);
    assert.equal(answer.status, 404, target);
    assert.equal(answer.headers['cache-control'], 'no-store');
  }
});

test('(−) no answer lets another origin read it or guess its type', async () => {
  const answers = [
    await get('/'),
    await get('/app/boot.js'),
    await get('/nope.js'),
    await get('/', { method: 'OPTIONS' }),
    await get('/', { host: 'example.test' }),
  ];
  for (const answer of answers) {
    assert.equal(answer.headers['x-content-type-options'], 'nosniff', String(answer.status));
    const shared = Object.keys(answer.headers).filter((name) => name.startsWith('access-control-'));
    assert.deepEqual(shared, [], String(answer.status));
  }
});

test('(−) symlinks and files made after the start are not served', async () => {
  const devDir = path.join(tmp, 'dev');
  const srcDir = path.join(tmp, 'src');
  const outside = path.join(tmp, 'outside');
  for (const dir of [devDir, srcDir, outside]) fs.mkdirSync(dir);
  fs.writeFileSync(path.join(outside, 'secret.txt'), 'secret');
  fs.writeFileSync(path.join(srcDir, 'a.js'), 'a');
  fs.writeFileSync(path.join(srcDir, 'later.js'), 'b');
  fs.symlinkSync(path.join(outside, 'secret.txt'), path.join(srcDir, 'link.txt'));
  fs.symlinkSync(outside, path.join(srcDir, 'folder'));
  const one = await start({ devDir, srcDir });
  const on = one.address().port;
  fs.writeFileSync(path.join(srcDir, 'new.js'), 'c');
  fs.rmSync(path.join(srcDir, 'later.js'));
  fs.symlinkSync(path.join(outside, 'secret.txt'), path.join(srcDir, 'later.js'));
  assert.equal((await get('/a.js', { on })).body, 'a');
  for (const target of ['/link.txt', '/folder/secret.txt', '/new.js', '/later.js', '/']) {
    assert.equal((await get(target, { on })).status, 404, target);
  }
});

test('(+) a taken port gives way to the next one', async () => {
  const first = createPreview();
  servers.push(first);
  const taken = await listen(first, 0);
  const second = createPreview();
  servers.push(second);
  const next = await listen(second, taken);
  assert.ok(next > taken && next < taken + 10, `${taken} -> ${next}`);
});

test('(−) no free port is an error', async () => {
  const first = createPreview();
  servers.push(first);
  const taken = await listen(first, 0);
  await assert.rejects(listen(createPreview(), taken, 1), { code: 'EADDRINUSE' });
});
