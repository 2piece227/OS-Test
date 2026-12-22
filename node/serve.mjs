// Static file server for web/. Any other static server works too.
// usage: node node/serve.mjs [port]
import { createServer } from 'node:http';
import { createReadStream, statSync } from 'node:fs';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../web/', import.meta.url));
const types = {
  '.html': 'text/html; charset=utf-8', '.css': 'text/css; charset=utf-8', '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json', '.wasm': 'application/wasm',
};

/**
 * `hook(path, file, res)` may answer a request itself by returning true;
 * tests use it to imitate failures and slow networks.
 */
export function serve(port = 0, hook = null) {
  const server = createServer((req, res) => {
    let path;
    try { path = decodeURIComponent(new URL(req.url, 'http://x').pathname); } catch { path = '/'; }
    if (path.endsWith('/')) path += 'index.html';
    const file = normalize(join(root, path));
    let st;
    try { st = file.startsWith(root) && statSync(file); } catch { st = null; }
    if (!st || !st.isFile()) {
      res.writeHead(404).end('not found');
      return;
    }
    if (hook?.(path, file, res)) return;
    res.writeHead(200, {
      'content-type': types[extname(file)] ?? 'application/octet-stream',
      'content-length': st.size,
      'cache-control': 'no-cache',
    });
    createReadStream(file).pipe(res);
  });
  return new Promise((ok) => server.listen(port, '127.0.0.1', () => ok(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const s = await serve(Number(process.argv[2] ?? 8080));
  console.log(`http://127.0.0.1:${s.address().port}/`);
}
