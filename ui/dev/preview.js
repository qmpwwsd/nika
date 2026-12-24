// Serves the page with the fake host to a browser, on this machine only:
//   node ui/dev/preview.js
// It answers with files of a listing made at the start. Nothing of a request is ever used as a path.
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

/** The page's CSP, as the app will send it. */
export const CSP =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const DEV = path.dirname(fileURLToPath(import.meta.url));
const SRC = path.join(DEV, '..', 'src');
const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
};

/** `[<address under prefix>, <file>]` of each file under `dir`; a symlink is neither a file nor a folder here. */
function filesUnder(dir, prefix) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(file, `${prefix}${entry.name}/`);
    return entry.isFile() ? [[`${prefix}${entry.name}`, file]] : [];
  });
}

function listingOf(devDir, srcDir) {
  const listing = new Map([...filesUnder(srcDir, '/'), ...filesUnder(devDir, '/dev/')]);
  const page = listing.get('/dev/index.html');
  listing.delete('/index.html');
  if (page) listing.set('/', page).set('/index.html', page);
  return listing;
}

/** The bytes of a listed file; null when it is gone or is a symlink by now. */
function bytesOf(file) {
  try {
    return fs.readFileSync(file, { flag: fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW });
  } catch {
    return null;
  }
}

function answer(response, status, type, body) {
  response.writeHead(status, {
    'Content-Type': type,
    'Content-Security-Policy': CSP,
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  response.end(body);
}

const refuse = (response, status) => answer(response, status, 'text/plain; charset=utf-8', `${status}\n`);

export function createPreview({ devDir = DEV, srcDir = SRC } = {}) {
  const listing = listingOf(devDir, srcDir);
  const server = http.createServer((request, response) => {
    const { port } = server.address();
    const { host } = request.headers;
    if (host !== `127.0.0.1:${port}` && host !== `localhost:${port}`) return refuse(response, 403);
    if (request.method !== 'GET') return refuse(response, 405);
    const address = request.url.split('?', 1)[0];
    const file = listing.get(address);
    const body = file ? bytesOf(file) : null;
    if (body === null) return refuse(response, 404);
    return answer(response, 200, TYPES[path.extname(file)] ?? 'application/octet-stream', body);
  });
  return server;
}

/** Listens on 127.0.0.1 at `first`, or at the next free port of `tries`, and gives the port. */
export function listen(server, first = 4173, tries = 10) {
  return new Promise((resolve, reject) => {
    const attempt = (n) => {
      const failed = (error) => {
        server.off('listening', listening);
        if (error.code === 'EADDRINUSE' && n + 1 < tries) attempt(n + 1);
        else reject(error);
      };
      const listening = () => {
        server.off('error', failed);
        resolve(server.address().port);
      };
      server.once('error', failed);
      server.once('listening', listening);
      server.listen(first === 0 ? 0 : first + n, '127.0.0.1');
    };
    attempt(0);
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const port = await listen(createPreview());
  process.stdout.write(`http://127.0.0.1:${port}/\n`);
}
