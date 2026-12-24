import { readFile, stat } from 'node:fs/promises';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { extname, join, resolve, sep } from 'node:path';
import { gzipSync } from 'node:zlib';
import { appHeaders } from './app-headers.ts';

// Serves a production build the way Caddy does (docker/caddy/serving.caddy): the header set of the app, gzip for text, hashed files under /assets/ cached for good, every other path falls back to
// the index page (ADR 0011) and is never cached. `vite preview` does none of the compression, and the
// transfer sizes it would report make Lighthouse's simulated throttling pessimistic compared with what a
// visitor of the real server gets. Used by the Lighthouse gate (T-25, #29); GET and HEAD only.

const TYPES: Readonly<Record<string, string>> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.map': 'application/json; charset=utf-8',
  '.wasm': 'application/wasm',
};

const INDEX_TYPE = 'text/html; charset=utf-8';

/** Types that compress well; fonts and images are already compressed. */
function compressible(type: string): boolean {
  return /^(?:text\/|application\/(?:json|wasm)|image\/svg)/.test(type);
}

/** The most of a request body the log keeps; the rest is read and dropped. */
export const BODY_LIMIT = 1_048_576;

/** A request as the server received it, for a test that must see what a browser sent but its own tooling does not report. */
export interface ServedRequest {
  readonly method: string;
  /** Path and query exactly as sent. */
  readonly target: string;
  /** Header names in lower case; a header sent twice is joined with `, `. */
  readonly headers: Readonly<Record<string, string>>;
  /** The first `BODY_LIMIT` bytes of the body, empty when there was none. */
  readonly body: Buffer;
}

export interface ServeOptions {
  /** Called for every request (any method, any path, answered or not) before the answer is sent. */
  readonly onRequest?: (request: ServedRequest) => void;
  /** A path (such as `/sw.js`) whose answer carries no Content-Security-Policy: for a test whose script there leaks on purpose. */
  readonly withoutPolicy?: string;
}

export interface RunningServer {
  /** `http://localhost:<port>/`: Lighthouse and the browser treat `localhost` as a secure origin, as the HTTPS of a real instance is. */
  readonly url: string;
  readonly close: () => Promise<void>;
}

interface Resolved {
  readonly path: string;
  readonly type: string;
  readonly cache: string;
}

async function isFile(path: string): Promise<boolean> {
  try {
    return (await stat(path)).isFile();
  } catch {
    return false;
  }
}

async function resolveRequest(root: string, pathname: string): Promise<Resolved | undefined> {
  const index: Resolved = { path: join(root, 'index.html'), type: INDEX_TYPE, cache: 'no-cache' };
  if (pathname === '/') {
    return index;
  }
  const path = resolve(root, `.${pathname}`);
  if (!path.startsWith(root + sep)) {
    return undefined;
  }
  const assets = pathname.startsWith('/assets/');
  if (await isFile(path)) {
    return {
      path,
      type: TYPES[extname(path)] ?? 'application/octet-stream',
      cache: assets ? 'public, max-age=31536000, immutable' : 'no-cache',
    };
  }
  // A missing asset is a 404, not a page of HTML; any other path is a route of the app.
  return assets ? undefined : index;
}

/** The request's headers by lower-case name; a header sent more than once is joined with `, `. */
function flatten(rawHeaders: readonly string[]): Record<string, string> {
  const flat: Record<string, string> = {};
  for (let at = 0; at < rawHeaders.length; at += 2) {
    const name = String(rawHeaders[at]).toLowerCase();
    const value = String(rawHeaders[at + 1]);
    const earlier = flat[name];
    flat[name] = earlier === undefined ? value : `${earlier}, ${value}`;
  }
  return flat;
}

/** Reads the body to its end (or to the connection's end), keeping at most `BODY_LIMIT` bytes. */
function readBody(request: IncomingMessage): Promise<Buffer> {
  return new Promise((done) => {
    const parts: Buffer[] = [];
    let kept = 0;
    request.on('data', (chunk: Buffer) => {
      const part = chunk.subarray(0, Math.max(0, BODY_LIMIT - kept));
      parts.push(part);
      kept += part.length;
    });
    const finish = (): void => {
      done(Buffer.concat(parts));
    };
    request.once('end', finish);
    request.once('close', finish);
  });
}

async function respond(
  root: string,
  request: IncomingMessage,
  response: ServerResponse,
): Promise<void> {
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    response.writeHead(405, { Allow: 'GET, HEAD' }).end();
    return;
  }
  let pathname: string;
  try {
    pathname = decodeURIComponent(new URL(request.url ?? '/', 'http://localhost').pathname);
  } catch {
    response.writeHead(400).end();
    return;
  }
  const found = await resolveRequest(root, pathname);
  if (found === undefined) {
    response.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' }).end('Not found');
    return;
  }
  let body = await readFile(found.path);
  const headers: Record<string, string> = {
    'Content-Type': found.type,
    'Cache-Control': found.cache,
  };
  if (compressible(found.type)) {
    headers['Vary'] = 'Accept-Encoding';
    if (/\bgzip\b/.test(request.headers['accept-encoding'] ?? '')) {
      body = gzipSync(body, { level: 9 });
      headers['Content-Encoding'] = 'gzip';
    }
  }
  headers['Content-Length'] = String(body.length);
  response.writeHead(200, headers).end(request.method === 'HEAD' ? undefined : body);
}

/**
 * Starts the server for the build in `dist` on a free port of the loopback interface. With
 * `onRequest` it hands over every request it receives, so that a test can see what the browser's
 * own reporting misses (a service worker's requests in Firefox).
 */
export async function serveBuild(dist: string, options: ServeOptions = {}): Promise<RunningServer> {
  const root = resolve(dist);
  const { onRequest, withoutPolicy } = options;
  const set = appHeaders();
  const server: Server = createServer((request, response) => {
    for (const [name, value] of Object.entries(set)) {
      if (name !== 'Content-Security-Policy' || request.url !== withoutPolicy) {
        response.setHeader(name, value);
      }
    }
    const answer = (): Promise<void> => respond(root, request, response);
    const served =
      onRequest === undefined
        ? answer()
        : readBody(request).then((body) => {
            onRequest({
              method: String(request.method),
              target: String(request.url),
              headers: flatten(request.rawHeaders),
              body,
            });
            return answer();
          });
    served.catch(() => {
      response.writeHead(500).end();
    });
  });
  await new Promise<void>((done, fail) => {
    server.once('error', fail);
    server.listen(0, '127.0.0.1', done);
  });
  const { port } = server.address() as AddressInfo;
  return {
    url: `http://localhost:${String(port)}/`,
    close: () =>
      new Promise<void>((done, fail) => {
        server.close((error) => {
          if (error === undefined) {
            done();
          } else {
            fail(error);
          }
        });
        server.closeAllConnections();
      }),
  };
}
