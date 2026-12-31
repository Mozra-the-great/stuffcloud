import type { BrowserContext, Page, Request, WebSocket } from '@playwright/test';
import { TOOL_CATEGORIES } from '@stuffcloud/tools';
import { describe, expect, it, vi } from 'vitest';
import { createA11yGate } from '../e2e/support/a11y.ts';
import { noise, sampleFile, sha256Hex } from '../e2e/support/files.ts';
import {
  ACCOUNT_PAGES,
  APPEARANCE_SETTING,
  describeViolations,
  fileNeedles,
  ignoredHosts,
  inspect,
  isAppAddress,
  isIgnoredHost,
  Navigations,
  NetworkRecorder,
  recordedFromServer,
  TOOLS_SETTING,
  type RecordedRequest,
  type Rule,
} from '../e2e/support/network.ts';
import { unnamed } from '../e2e/support/storage.ts';
import { ADMIN_PAGES, adminPath } from '../src/admin/pages.ts';
import type { ServedRequest } from '../scripts/static-server.ts';

/**
 * The privacy check of the end-to-end suite is only worth something if it can fail, so its
 * rules are tested here without a browser: both sides of every rule, every encoding it looks for.
 */

const ORIGIN = 'http://127.0.0.1:4173';

function request(overrides: Partial<RecordedRequest> = {}): RecordedRequest {
  return {
    url: `${ORIGIN}/assets/tool-abc123.js`,
    method: 'GET',
    resourceType: 'script',
    headers: { accept: '*/*' },
    body: null,
    serviceWorker: false,
    ...overrides,
  };
}

function rules(found: readonly { readonly rule: Rule }[]): Rule[] {
  return found.map((violation) => violation.rule);
}

describe('noise and sample files', () => {
  it('is the same every time and as long as asked', () => {
    expect(noise(100, 7)).toEqual(noise(100, 7));
    expect(noise(0, 7)).toHaveLength(0);
    expect(noise(1, 7)).toHaveLength(1);
    expect(noise(4096, 7)).toHaveLength(4096);
  });

  it('differs between seeds', () => {
    expect(noise(64, 1).equals(noise(64, 2))).toBe(false);
  });

  it('has no repeated 16-byte window, so a hit in a request is never a coincidence', () => {
    const bytes = noise(20_000, 0x1234abcd);
    const seen = new Set<string>();
    for (let at = 0; at + 16 <= bytes.length; at += 1) {
      seen.add(bytes.subarray(at, at + 16).toString('hex'));
    }
    expect(seen.size).toBe(bytes.length - 15);
  });

  it('refuses a size that is not a whole number of bytes or a zero seed', () => {
    expect(() => noise(-1, 1)).toThrow('size must be a whole number of bytes, got -1');
    expect(() => noise(1.5, 1)).toThrow('size must be a whole number of bytes, got 1.5');
    expect(() => noise(10, 0)).toThrow('the seed must be a non-zero integer');
    expect(() => noise(10, 0.5)).toThrow('the seed must be a non-zero integer');
  });

  it('describes a sample file and hashes it with SHA-256', () => {
    const file = sampleFile('a.bin', 10, 5);
    expect(file).toMatchObject({ name: 'a.bin', mimeType: 'application/octet-stream' });
    expect(file.buffer).toEqual(noise(10, 5));
    expect(sha256Hex(Buffer.from('abc'))).toBe(
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
    );
  });
});

describe('fileNeedles', () => {
  const file = noise(500, 99);

  it('refuses an empty file', () => {
    expect(() => fileNeedles(Buffer.alloc(0))).toThrow('an empty file has nothing to look for');
  });

  it('searches a file shorter than a window whole', () => {
    const tiny = Buffer.from([1, 2, 3]);
    const raw = fileNeedles(tiny).filter((needle) => needle.form === 'raw');
    expect(raw).toHaveLength(1);
    expect(raw[0]?.bytes).toEqual(tiny);
  });

  it('covers the start, the middle and the end of the file', () => {
    const raw = fileNeedles(file)
      .filter((needle) => needle.form === 'raw')
      .map((needle) => needle.bytes);
    expect(raw).toEqual([file.subarray(0, 24), file.subarray(238, 262), file.subarray(476, 500)]);
  });

  const encodings: readonly [string, (bytes: Buffer) => string][] = [
    ['raw bytes', (bytes) => bytes.toString('latin1')],
    ['hex', (bytes) => bytes.toString('hex')],
    ['base64', (bytes) => bytes.toString('base64')],
    ['base64url', (bytes) => bytes.toString('base64url')],
    [
      'percent escapes',
      (bytes) => [...bytes].map((byte) => `%${byte.toString(16).padStart(2, '0')}`).join(''),
    ],
    ['percent-escaped base64', (bytes) => encodeURIComponent(bytes.toString('base64'))],
  ];

  describe.each(encodings)('finds the file as %s', (_name, encode) => {
    it.each([
      ['the whole file', 0, 500],
      ['a chunk from byte 0', 0, 200],
      ['a chunk from byte 1', 1, 300],
      ['a chunk from byte 2', 2, 300],
      ['a chunk from the middle', 100, 400],
      ['the tail', 250, 500],
    ])('in %s', (_where, from, to) => {
      const found = inspect(
        request({ url: `${ORIGIN}/assets/x.js?d=${encode(file.subarray(from, to))}` }),
        ORIGIN,
        fileNeedles(file),
      );
      expect(rules(found)).toContain('content');
    });
  });

  it('finds it in a body and in a header too', () => {
    const needles = fileNeedles(file);
    expect(rules(inspect(request({ body: file }), ORIGIN, needles))).toContain('content');
    expect(
      rules(inspect(request({ headers: { 'x-trace': file.toString('hex') } }), ORIGIN, needles)),
    ).toContain('content');
  });

  it('does not find another file, or the same file one byte off in every window', () => {
    const needles = fileNeedles(file);
    const other = noise(500, 100);
    expect(rules(inspect(request({ body: other }), ORIGIN, needles))).not.toContain('content');
    const damaged = Buffer.from(file);
    for (let at = 10; at < damaged.length; at += 20) {
      damaged[at] = (damaged[at] ?? 0) ^ 0xff;
    }
    expect(rules(inspect(request({ body: damaged }), ORIGIN, needles))).not.toContain('content');
  });
});

describe('inspect', () => {
  it('accepts a GET of an own asset, a HEAD, and the page itself', () => {
    expect(inspect(request(), ORIGIN)).toEqual([]);
    expect(inspect(request({ method: 'HEAD' }), ORIGIN)).toEqual([]);
    expect(
      inspect(request({ url: `${ORIGIN}/tools/sample-tool`, resourceType: 'document' }), ORIGIN),
    ).toEqual([]);
  });

  it('ignores data: and blob: URLs, which never leave the browser', () => {
    expect(
      inspect(request({ url: 'data:,', method: 'POST', body: Buffer.from('x') }), ORIGIN),
    ).toEqual([]);
    expect(inspect(request({ url: `blob:${ORIGIN}/1234`, resourceType: 'fetch' }), ORIGIN)).toEqual(
      [],
    );
  });

  it('flags another origin, on every difference of scheme, host and port', () => {
    for (const url of [
      'https://collector.example.invalid/assets/a.js',
      'http://127.0.0.1:4174/assets/a.js',
      'https://127.0.0.1:4173/assets/a.js',
      'http://localhost:4173/assets/a.js',
    ]) {
      expect(rules(inspect(request({ url }), ORIGIN))).toEqual(['origin']);
    }
  });

  it('flags every method but GET and HEAD', () => {
    for (const method of ['POST', 'PUT', 'PATCH', 'DELETE', 'OPTIONS']) {
      expect(rules(inspect(request({ method }), ORIGIN))).toEqual(['method']);
    }
  });

  it('flags a body, but not an empty one', () => {
    expect(rules(inspect(request({ body: Buffer.from('x') }), ORIGIN))).toEqual(['body']);
    expect(inspect(request({ body: Buffer.alloc(0) }), ORIGIN)).toEqual([]);
  });

  it('flags a request outside /assets/ unless it is the page', () => {
    for (const url of [
      `${ORIGIN}/__leak`,
      `${ORIGIN}/`,
      `${ORIGIN}/assetsx/a.js`,
      `${ORIGIN}/api/x`,
    ]) {
      expect(rules(inspect(request({ url, resourceType: 'fetch' }), ORIGIN))).toEqual(['path']);
    }
    expect(inspect(request({ url: `${ORIGIN}/`, resourceType: 'document' }), ORIGIN)).toEqual([]);
  });

  it('flags a query string on an asset, however short', () => {
    expect(rules(inspect(request({ url: `${ORIGIN}/assets/a.js?x` }), ORIGIN))).toEqual(['query']);
    expect(inspect(request({ url: `${ORIGIN}/assets/a.js` }), ORIGIN)).toEqual([]);
  });

  it('reports every rule a request breaks, with a shortened URL', () => {
    const long = `https://collector.example.invalid/${'a'.repeat(300)}`;
    const found = inspect(
      request({ url: long, method: 'POST', resourceType: 'fetch', body: Buffer.from('payload') }),
      ORIGIN,
    );
    expect(rules(found)).toEqual(['origin', 'method', 'body', 'path']);
    expect(found.every((violation) => violation.url.length === 160)).toBe(true);
  });

  it('survives a URL that is not valid percent-encoding', () => {
    const file = noise(100, 3);
    const found = inspect(
      request({ url: `${ORIGIN}/assets/a.js?d=%E0%A4%A` }),
      ORIGIN,
      fileNeedles(file),
    );
    expect(rules(found)).toEqual(['query']);
  });

  it('describes violations one per line', () => {
    const found = inspect(request({ method: 'POST' }), ORIGIN);
    expect(describeViolations(found)).toBe(
      `[method] ${ORIGIN}/assets/tool-abc123.js (POST request)`,
    );
    expect(describeViolations([])).toBe('');
  });
});

describe('the address of a page (a document request)', () => {
  const page = (path: string, overrides: Partial<RecordedRequest> = {}): RecordedRequest =>
    request({ url: `${ORIGIN}${path}`, resourceType: 'document', ...overrides });
  const check = (path: string, overrides: Partial<RecordedRequest> = {}): Rule[] =>
    rules(inspect(page(path, overrides), ORIGIN));

  it('accepts any route without a query string, the not-found page included', () => {
    for (const path of ['/', '/tools', '/tools/base64', '/nowhere', '/this/is/not/a/page']) {
      expect(check(path), path).toEqual([]);
    }
  });

  it('accepts the category filter of the tool list with each known category, and only that', () => {
    expect(TOOL_CATEGORIES.length).toBeGreaterThan(0);
    for (const category of TOOL_CATEGORIES) {
      expect(check(`/tools?category=${category}`), category).toEqual([]);
    }
  });

  it('flags any other query string on a page, however short', () => {
    for (const path of [
      '/?d=1',
      '/?x',
      '/tools/base64?d=1',
      '/tools/sample-tool?category=text',
      '/nowhere?category=pdf',
      '/tools/?category=pdf',
      '/tools?d=1',
      '/tools?category',
      '/tools?category=',
      '/tools?category=nope',
      '/tools?category=PDF',
      '/tools?category=pdf&d=1',
      '/tools?d=1&category=pdf',
      '/tools?category=pdf&category=text',
      '/tools?category=pdf%00',
      '/tools?category=%70df',
      '/tools?category=pdf=',
      '/tools?category=pdfx',
      '/tools?Category=pdf',
      '/tools?category[]=pdf',
      '/tools?category=eyJrIjoiZGF0YSJ9',
    ]) {
      expect(check(path), path).toEqual(['query']);
    }
  });

  it('says how long the query string is, not what it holds', () => {
    const [violation] = inspect(page('/?d=abcdef'), ORIGIN);
    expect(violation?.rule).toBe('query');
    expect(violation?.detail).toBe('a document request carries a query string of 9 characters');
  });

  it('flags data in the query of a page whatever its encoding, and finds the content too when it can', () => {
    const file = noise(300, 21);
    const needles = fileNeedles(file);
    // Compressed or encrypted data is no needle: the query rule is the only one that sees it.
    const disguised = Buffer.from(file).reverse().toString('base64url');
    expect(rules(inspect(page(`/?d=${disguised}`), ORIGIN, needles))).toEqual(['query']);
    // A raw copy is found by both rules.
    expect(rules(inspect(page(`/?d=${file.toString('hex')}`), ORIGIN, needles))).toEqual([
      'query',
      'content',
    ]);
  });

  it('keeps the other rules for a page, and treats the request of a worker as no page', () => {
    expect(check('/tools/base64', { method: 'POST' })).toEqual(['method']);
    expect(check('/tools/base64', { body: Buffer.from('x') })).toEqual(['body']);
    expect(
      rules(inspect(page('/tools/base64', { url: 'https://other.example/' }), ORIGIN)),
    ).toEqual(['origin']);
    // A document request of the worker is no navigation of the page: its path counts.
    expect(check('/tools/base64', { serviceWorker: true })).toEqual(['path']);
  });

  it('is an address of the app without a query, or with the category filter alone', () => {
    const address = (path: string): boolean => isAppAddress(new URL(path, ORIGIN));
    expect(address('/')).toBe(true);
    expect(address('/anything/at/all')).toBe(true);
    expect(address('/tools?category=text')).toBe(true);
    expect(address('/tools?category=text&x=1')).toBe(false);
    expect(address('/x?category=text')).toBe(false);
    expect(address('/?x')).toBe(false);
  });

  it('is an address of the login page only with an account page to go back to', () => {
    const address = (path: string): boolean => isAppAddress(new URL(path, ORIGIN));
    expect(address('/login')).toBe(true);
    expect(address('/login?next=%2Faccount')).toBe(true);
    expect(address('/login?next=%2Flogin')).toBe(true);
    for (const path of [
      '/login?next=/account',
      '/login?next=%2Faccount&x=1',
      '/login?next=%2Faccount%2Fx',
      '/login?next=%2Ftools',
      '/login?next=',
      '/login?password=x',
      '/login?category=text',
      '/account?next=%2Faccount',
      '/tools?next=%2Faccount',
    ]) {
      expect(address(path), path).toBe(false);
    }
  });
});

describe('the way back from a provider', () => {
  const STATE = 'ab'.repeat(32);
  const address = (path: string): boolean => isAppAddress(new URL(path, ORIGIN));

  it('is an address with an answer of the right form', () => {
    for (const query of [
      `state=${STATE}&code=c0de_-X`,
      `state=${STATE}&code=c0de&iss=https%3A%2F%2Fid.example.com%2F`,
      `error=access_denied&state=${STATE}`,
    ]) {
      expect(address(`/login/oidc?${query}`), query).toBe(true);
    }
  });

  it('is nothing wider', () => {
    for (const path of [
      `/login/oidc?state=${STATE}&code=a%20b`,
      `/login/oidc?state=${STATE}x&code=c0de`,
      `/login/oidc?state=${STATE}&code=c0de&code=c0de`,
      `/login/oidc?state=${STATE}&code=c0de&x=1`,
      `/login/oidc?state=${STATE}&code=${'c'.repeat(65)}`,
      '/login/oidc?iss=https%3A%2F%2Fother.example%2F',
      '/login/oidc?error=A%20text',
      `/login?state=${STATE}&code=c0de`,
      `/login/oidc/x?state=${STATE}&code=c0de`,
      `/tools?state=${STATE}`,
    ]) {
      expect(address(path), path).toBe(false);
    }
  });
});

describe('the exemptions for the offline worker (ADR 0017)', () => {
  const NAV = `${ORIGIN}/tools/base64`;
  /** One navigation to `urls`, each; a fresh budget for every call, as `take` uses it up. */
  const navigations = (...urls: string[]): Navigations => {
    const made = new Navigations();
    for (const url of urls) {
      made.add(url);
    }
    return made;
  };

  it('lets the browser fetch the worker script, and only to register or update it, without a query', () => {
    for (const serviceWorker of [false, true]) {
      expect(inspect(request({ url: `${ORIGIN}/sw.js`, serviceWorker }), ORIGIN)).toEqual([]);
      expect(
        inspect(request({ url: `${ORIGIN}/sw.js`, resourceType: 'other', serviceWorker }), ORIGIN),
      ).toEqual([]);
      for (const resourceType of ['fetch', 'xhr', 'image', 'document-ish']) {
        expect(
          rules(inspect(request({ url: `${ORIGIN}/sw.js`, resourceType, serviceWorker }), ORIGIN)),
        ).toEqual(['path']);
      }
    }
    expect(
      rules(inspect(request({ url: `${ORIGIN}/sw.js`, resourceType: 'fetch' }), ORIGIN)),
    ).toEqual(['path']);
    expect(rules(inspect(request({ url: `${ORIGIN}/sw.js?v=1` }), ORIGIN))).toEqual(['path']);
    expect(rules(inspect(request({ url: `${ORIGIN}/sw.jsx` }), ORIGIN))).toEqual(['path']);
    expect(rules(inspect(request({ url: `${ORIGIN}/x/sw.js` }), ORIGIN))).toEqual(['path']);
  });

  it('lets the service worker fetch the shell page, and nobody else', () => {
    const shell = { url: `${ORIGIN}/`, resourceType: 'fetch' };
    expect(inspect(request({ ...shell, serviceWorker: true }), ORIGIN)).toEqual([]);
    expect(rules(inspect(request(shell), ORIGIN))).toEqual(['path']);
    expect(
      rules(inspect(request({ ...shell, url: `${ORIGIN}/?q=1`, serviceWorker: true }), ORIGIN)),
    ).toEqual(['path']);
  });

  it('lets the service worker pass on exactly the navigations the page made', () => {
    const forwarded = { url: NAV, resourceType: 'fetch', serviceWorker: true };
    expect(inspect(request(forwarded), ORIGIN, [], navigations(NAV))).toEqual([]);
    expect(rules(inspect(request(forwarded), ORIGIN))).toEqual(['path']);
    expect(
      rules(inspect(request({ ...forwarded, serviceWorker: false }), ORIGIN, [], navigations(NAV))),
    ).toEqual(['path']);
    expect(
      rules(inspect(request({ ...forwarded, url: `${NAV}/x` }), ORIGIN, [], navigations(NAV))),
    ).toEqual(['path']);
    const withQuery = `${NAV}?d=1`;
    expect(
      rules(inspect(request({ ...forwarded, url: withQuery }), ORIGIN, [], navigations(withQuery))),
    ).toEqual(['path']);
  });

  it('lets the worker pass on a navigation to the category filter, once, and no other query', () => {
    const filter = `${ORIGIN}/tools?category=pdf`;
    const forwarded = request({ url: filter, resourceType: 'fetch', serviceWorker: true });
    const once = navigations(filter);
    expect(inspect(forwarded, ORIGIN, [], once)).toEqual([]);
    expect(rules(inspect(forwarded, ORIGIN, [], once))).toEqual(['path']);
    // Without the navigation, as a page `fetch`, and for another type it is no exemption.
    expect(rules(inspect(forwarded, ORIGIN))).toEqual(['path']);
    expect(
      rules(
        inspect(request({ ...forwarded, serviceWorker: false }), ORIGIN, [], navigations(filter)),
      ),
    ).toEqual(['path']);
    expect(
      rules(
        inspect(request({ ...forwarded, resourceType: 'script' }), ORIGIN, [], navigations(filter)),
      ),
    ).toEqual(['path']);
    // Navigations to anything else with a query are no address of the app; nor does the page's
    // own address (a violation as well) make the worker's pass-through one.
    for (const other of ['/tools?category=nope', '/tools?category=pdf&d=1', '/?category=pdf']) {
      const url = `${ORIGIN}${other}`;
      expect(
        rules(inspect(request({ ...forwarded, url }), ORIGIN, [], navigations(url))),
        other,
      ).toEqual(['path']);
    }
  });

  it('lets the worker pass on one request for each navigation, and no repeat', () => {
    const forwarded = request({ url: NAV, resourceType: 'fetch', serviceWorker: true });
    const once = navigations(NAV);
    expect(inspect(forwarded, ORIGIN, [], once)).toEqual([]);
    expect(rules(inspect(forwarded, ORIGIN, [], once))).toEqual(['path']);
    expect(rules(inspect(forwarded, ORIGIN, [], once))).toEqual(['path']);
    const twice = navigations(NAV, NAV);
    expect(inspect(forwarded, ORIGIN, [], twice)).toEqual([]);
    expect(inspect(forwarded, ORIGIN, [], twice)).toEqual([]);
    expect(rules(inspect(forwarded, ORIGIN, [], twice))).toEqual(['path']);
    // Another URL has its own count.
    const other = request({ url: `${ORIGIN}/tools`, resourceType: 'fetch', serviceWorker: true });
    const mixed = navigations(NAV, `${ORIGIN}/tools`);
    expect(inspect(forwarded, ORIGIN, [], mixed)).toEqual([]);
    expect(inspect(other, ORIGIN, [], mixed)).toEqual([]);
    expect(rules(inspect(other, ORIGIN, [], mixed))).toEqual(['path']);
  });

  it('uses a navigation up only for a request it covers', () => {
    const budget = navigations(NAV);
    // Refused for its type, its sender, a query or the method: the navigation stays available.
    expect(
      rules(
        inspect(
          request({ url: NAV, resourceType: 'xhr', serviceWorker: true }),
          ORIGIN,
          [],
          budget,
        ),
      ),
    ).toEqual(['path']);
    expect(
      rules(
        inspect(
          request({ url: NAV, resourceType: 'fetch', serviceWorker: false }),
          ORIGIN,
          [],
          budget,
        ),
      ),
    ).toEqual(['path']);
    expect(
      inspect(
        request({ url: NAV, resourceType: 'fetch', serviceWorker: true }),
        ORIGIN,
        [],
        budget,
      ),
    ).toEqual([]);
  });

  it('counts the shell page of the worker without using a navigation up', () => {
    const budget = navigations(`${ORIGIN}/`);
    const shell = request({ url: `${ORIGIN}/`, resourceType: 'fetch', serviceWorker: true });
    for (let n = 0; n < 3; n += 1) {
      expect(inspect(shell, ORIGIN, [], budget)).toEqual([]);
    }
    expect(budget.take(`${ORIGIN}/`)).toBe(true);
  });

  it('covers the shell page and the navigations for the resource type fetch only', () => {
    for (const resourceType of [
      'script',
      'other',
      'document',
      'xhr',
      'image',
      'stylesheet',
      'ping',
    ]) {
      for (const url of [`${ORIGIN}/`, NAV]) {
        expect(
          rules(
            inspect(
              request({ url, resourceType, serviceWorker: true }),
              ORIGIN,
              [],
              navigations(NAV),
            ),
          ),
          `${resourceType} ${url}`,
        ).toEqual(['path']);
      }
    }
  });

  it('keeps every other rule for exempt paths', () => {
    const file = noise(300, 5);
    const needles = fileNeedles(file);
    const leak = request({
      url: `${ORIGIN}/`,
      method: 'POST',
      body: file,
      resourceType: 'fetch',
      serviceWorker: true,
    });
    expect(rules(inspect(leak, ORIGIN, needles))).toEqual(['method', 'body', 'content']);
    expect(rules(inspect(request({ url: 'https://other.example/sw.js' }), ORIGIN))).toEqual([
      'origin',
    ]);
    expect(
      rules(
        inspect(
          request({ url: NAV, resourceType: 'fetch', serviceWorker: true, method: 'POST' }),
          ORIGIN,
          [],
          navigations(NAV),
        ),
      ),
    ).toEqual(['method']);
    // The service worker's assets follow the asset rules.
    expect(
      rules(inspect(request({ url: `${ORIGIN}/assets/a.js?x`, serviceWorker: true }), ORIGIN)),
    ).toEqual(['query']);
    expect(
      rules(inspect(request({ url: `${ORIGIN}/collect`, serviceWorker: true }), ORIGIN)),
    ).toEqual(['path']);
  });
});

describe.each([
  ['the season (SPEC 12, #199)', APPEARANCE_SETTING, '/api/v1/settings/appearance'],
  ['the tool switches (ADR 0038)', TOOLS_SETTING, '/api/v1/settings/tools'],
])('the exemption for the setting of %s', (_name, path, address) => {
  const SETTING = `${ORIGIN}${path}`;

  it('lets the page fetch the settings group, without a query', () => {
    expect(path).toBe(address);
    expect(inspect(request({ url: SETTING, resourceType: 'fetch' }), ORIGIN)).toEqual([]);
    expect(
      rules(inspect(request({ url: `${SETTING}?x=1`, resourceType: 'fetch' }), ORIGIN)),
    ).toEqual(['path']);
    for (const resourceType of ['xhr', 'script', 'image', 'other']) {
      expect(rules(inspect(request({ url: SETTING, resourceType }), ORIGIN)), resourceType).toEqual(
        ['path'],
      );
    }
    expect(
      rules(inspect(request({ url: SETTING, resourceType: 'fetch', serviceWorker: true }), ORIGIN)),
    ).toEqual(['path']);
    for (const other of ['/api/v1/settings/signup', `${path}/x`, path.slice(0, -1)]) {
      expect(
        rules(inspect(request({ url: `${ORIGIN}${other}`, resourceType: 'fetch' }), ORIGIN)),
        other,
      ).toEqual(['path']);
    }
  });

  it('keeps the method, body, origin and content rules for it', () => {
    const file = noise(300, 7);
    const leak = request({ url: SETTING, resourceType: 'fetch', method: 'PUT', body: file });
    expect(rules(inspect(leak, ORIGIN, fileNeedles(file)))).toEqual(['method', 'body', 'content']);
    expect(
      rules(
        inspect(request({ url: `https://other.example${path}`, resourceType: 'fetch' }), ORIGIN),
      ),
    ).toEqual(['origin']);
  });
});

describe('the exemption for the pages about the server (A-12, ADR 0044)', () => {
  const read = (overrides: Partial<RecordedRequest> = {}): Rule[] =>
    rules(
      inspect(
        request({
          url: `${ORIGIN}/api/v1/settings/legal`,
          resourceType: 'fetch',
          page: `${ORIGIN}/privacy`,
          ...overrides,
        }),
        ORIGIN,
      ),
    );

  it('lets the two pages read two addresses', () => {
    for (const page of ['/privacy', '/imprint']) {
      for (const url of ['/api/v1/settings/legal', '/api/v1/features']) {
        expect(read({ page: `${ORIGIN}${page}`, url: `${ORIGIN}${url}` }), page + url).toEqual([]);
      }
    }
  });

  it('is no wider', () => {
    for (const page of [
      `${ORIGIN}/`,
      `${ORIGIN}/tools/base64`,
      `${ORIGIN}/privacy/x`,
      'https://other.example/privacy',
      undefined,
    ]) {
      expect(read({ page }), String(page)).toEqual(['path']);
    }
    for (const url of [
      '/api/v1/settings/legal?x=1',
      '/api/v1/settings/smtp',
      '/api/v1/featuresx',
    ]) {
      expect(read({ url: `${ORIGIN}${url}` }), url).toEqual(['path']);
    }
    expect(read({ serviceWorker: true })).toEqual(['path']);
    expect(read({ resourceType: 'xhr' })).toEqual(['path']);
    expect(read({ method: 'PUT', body: Buffer.from('{}') })).toEqual(['method', 'body']);
    expect(read({ url: 'https://other.example/api/v1/features' })).toContain('origin');
  });
});

describe('what the pages leave in the browser (A-12)', () => {
  const known = {
    cookies: { session: '__Host-a' },
    storage: { locale: 'app.locale' },
    cachePrefix: 'app-',
  };
  const nothing = { cookies: [], storage: [], caches: [], databases: [] };

  it('is fine when the privacy page names it', () => {
    expect(unnamed(nothing, known)).toEqual([]);
    expect(
      unnamed(
        { cookies: ['__Host-a'], storage: ['app.locale'], caches: ['app-1'], databases: [] },
        known,
      ),
    ).toEqual([]);
  });

  it('is reported by its kind and name otherwise', () => {
    expect(
      unnamed(
        { cookies: ['b'], storage: ['app.locale2'], caches: ['x-app-1'], databases: ['db'] },
        known,
      ),
    ).toEqual(['cookie b', 'storage app.locale2', 'cache x-app-1', 'database db']);
  });
});

describe('the exemption for the account pages (#141, ADR 0028)', () => {
  const call = (overrides: Partial<RecordedRequest> = {}): RecordedRequest =>
    request({
      url: `${ORIGIN}/api/v1/auth/login`,
      method: 'POST',
      resourceType: 'fetch',
      body: Buffer.from('{}'),
      page: `${ORIGIN}/login?next=%2Faccount`,
      ...overrides,
    });
  const check = (made: RecordedRequest, allowed = true): Rule[] =>
    rules(inspect(made, ORIGIN, [], new Navigations(), allowed));

  it('lets the account pages, and no others, call the API', () => {
    expect(ACCOUNT_PAGES).toEqual([
      '/login',
      '/login/oidc',
      '/register',
      '/password-reset',
      '/account',
      '/account/password',
      '/account/second-factor',
      '/account/passkeys',
      '/account/provider',
      '/account/sessions',
      '/account/tokens',
      '/account/data',
      '/account/usage',
      '/account/upload',
      '/account/texts',
      '/edit',
      '/upload',
      '/admin',
      '/admin/users',
      '/admin/sign-up',
      '/admin/second-factor',
      '/admin/single-sign-on',
      '/admin/provider-only',
      '/admin/invitations',
      '/admin/reset-link',
      '/admin/mail',
      '/admin/secrets',
      '/admin/reserved-names',
      '/admin/zones',
      '/admin/quotas',
      '/admin/usage',
      '/admin/reports',
      '/admin/lifetimes',
      '/admin/texts',
      '/admin/archives',
      '/admin/anonymous-sites',
      '/admin/service-accounts',
      '/admin/tokens',
      '/admin/token-limits',
      '/admin/tools',
      '/admin/legal',
      '/admin/audit',
      '/admin/season',
    ]);
    expect(ACCOUNT_PAGES).toEqual(expect.arrayContaining(ADMIN_PAGES.map(adminPath)));
    for (const path of ACCOUNT_PAGES) {
      expect(check(call({ page: `${ORIGIN}${path}` })), path).toEqual([]);
    }
    for (const page of [
      `${ORIGIN}/tools/base64`,
      `${ORIGIN}/tools/login`,
      `${ORIGIN}/`,
      `${ORIGIN}/login/x`,
      `${ORIGIN}/admin/other`,
      `${ORIGIN}/admin/season/x`,
      `${ORIGIN}/tools?next=/login`,
      `${ORIGIN}/tools#/account`,
      'https://other.example/login',
      'about:blank',
      undefined,
    ]) {
      expect(check(call({ page })), String(page)).toEqual(['method', 'body', 'path']);
    }
  });

  it('holds only in a test with the mocked API', () => {
    expect(check(call(), false)).toEqual(['method', 'body', 'path']);
    expect(rules(inspect(call(), ORIGIN))).toEqual(['method', 'body', 'path']);
  });

  it('covers a fetch of the page below /api/v1/ and nothing wider', () => {
    const strict = ['method', 'body', 'path'];
    expect(check(call({ serviceWorker: true }))).toEqual(strict);
    for (const resourceType of ['xhr', 'ping', 'other', 'script']) {
      expect(check(call({ resourceType })), resourceType).toEqual(strict);
    }
    for (const path of ['/api/v2/x', '/api/v1', '/collect', '/api/v1/../../collect', '/API/v1/x']) {
      expect(check(call({ url: `${ORIGIN}${path}` })), path).toEqual(strict);
    }
    expect(check(call({ url: `${ORIGIN}/api/v1/auth/login?d=x` }))).toEqual(strict);
    expect(check(call({ url: 'https://other.example/api/v1/auth/login' }))).toEqual([
      'origin',
      ...strict,
    ]);
  });

  it('lets an admin page ask for a dry run of a settings group, and nothing else in a query', () => {
    const strict = ['method', 'body', 'path'];
    const page = `${ORIGIN}/admin/sign-up`;
    const url = `${ORIGIN}/api/v1/settings/signup?dry_run=true`;
    expect(check(call({ page, url, method: 'PUT' }))).toEqual([]);
    expect(check(call({ page, url, method: 'DELETE' }))).toEqual([]);
    const rewrap = `${ORIGIN}/api/v1/admin/secrets/rewrap?dry_run=true`;
    expect(check(call({ page: `${ORIGIN}/admin/secrets`, url: rewrap }))).toEqual([]);
    expect(check(call({ page, url: rewrap.replace('rewrap', 'rewrap/x') }))).toEqual(strict);
    const token = `${ORIGIN}/api/v1/admin/users/backup-bot/tokens/nightly.1`;
    const tokens = `${ORIGIN}/admin/tokens`;
    for (const [method, path] of [
      ['DELETE', ''],
      ['PUT', ''],
      ['POST', '/rotate'],
    ] as const) {
      const dry = `${token}${path}?dry_run=true`;
      expect(check(call({ page: tokens, url: dry, method }))).toEqual([]);
      expect(check(call({ page: `${ORIGIN}/account`, url: dry, method }))).toEqual(strict);
    }
    for (const path of [
      'admin/users/backup-bot/tokens',
      'admin/users/bob.b-1/sign-in',
      'admin/service-accounts/backup-bot',
    ]) {
      const dry = `${ORIGIN}/api/v1/${path}?dry_run=true`;
      expect(check(call({ page: tokens, url: dry, method: 'DELETE' })), path).toEqual([]);
      expect(check(call({ page: tokens, url: `${dry}&x=1`, method: 'DELETE' }))).toEqual(strict);
      expect(check(call({ page: tokens, url: dry.replace('?', '/x/y?') }))).toEqual(strict);
      expect(check(call({ page: tokens, url: dry.replace('v1/', 'v1/x/') }))).toEqual(strict);
      expect(check(call({ page: tokens, url: dry, method: 'GET', body: null }))).toEqual(['path']);
    }
    const zone = `${ORIGIN}/api/v1/zones/web-1.example.org?dry_run=true`;
    const zones = `${ORIGIN}/admin/zones`;
    expect(check(call({ page: zones, url: zone, method: 'PUT' }))).toEqual([]);
    expect(check(call({ page: `${ORIGIN}/account`, url: zone, method: 'PUT' }))).toEqual(strict);
    for (const other of [
      zone.replace('?', '/x?'),
      zone.replace('zones/', 'x/zones/'),
      zone.replace('web-1.example.org', ''),
      zone.replace('web', 'web%20'),
    ]) {
      expect(check(call({ page: zones, url: other, method: 'PUT' })), other).toEqual(strict);
    }
    // The release of a former address of the server says that it is meant.
    const release = `${ORIGIN}/api/v1/zones/web-1.example.org/held-names/old-1?former_app=true`;
    const remove = (url: string, from = zones, method = 'DELETE'): string[] =>
      check(call({ page: from, url, method }));
    expect(remove(release)).toEqual([]);
    expect(remove(release, page)).toEqual(strict);
    expect(remove(release, zones, 'PUT')).toEqual(strict);
    for (const other of [
      `${release}&x=1`,
      release.replace('true', 'x'),
      release.replace('old-1', ''),
      release.replace('old-1', 'old-1/x'),
      release.replace('zones/', 'x/zones/'),
      release.replace('held-names', 'x'),
    ]) {
      expect(remove(other), other).toEqual(strict);
    }
    for (const path of ['/rotate/x', '/other', '%20x', '/']) {
      expect(check(call({ page: tokens, url: `${token}${path}?dry_run=true` })), path).toEqual(
        strict,
      );
    }
    expect(
      check(call({ page: tokens, url: `${ORIGIN}/api/v1/x/admin/users/a/tokens/b?dry_run=true` })),
    ).toEqual(strict);
    expect(check(call({ page, url, method: 'PUT' }), false)).toEqual(strict);
    expect(check(call({ page, url, method: 'GET', body: null }))).toEqual(['path']);
    for (const other of ['/account', '/admin', '/tools/base64']) {
      expect(check(call({ page: `${ORIGIN}${other}`, url, method: 'PUT' })), other).toEqual(strict);
    }
    for (const path of [
      '/settings/signup?dry_run=false',
      '/settings/signup?dry_run=true&x=1',
      '/settings/signup?x=dry_run=true',
      '/account/password?dry_run=true',
    ]) {
      expect(check(call({ page, url: `${ORIGIN}/api/v1${path}` })), path).toEqual(strict);
    }
  });

  it('lets the page of the own data ask for the copy with the files, and nothing wider', () => {
    const strict = ['method', 'body', 'path'];
    const page = `${ORIGIN}/account/data`;
    const copy = `${ORIGIN}/api/v1/account/export`;
    expect(check(call({ page, url: `${copy}?files=true` }))).toEqual([]);
    expect(check(call({ page, url: `${copy}?files=true` }), false)).toEqual(strict);
    expect(check(call({ page: `${ORIGIN}/account`, url: `${copy}?files=true` }))).toEqual(strict);
    expect(check(call({ page, url: `${copy}?files=true`, method: 'GET', body: null }))).toEqual([
      'path',
    ]);
    for (const other of [
      `${copy}?files=false`,
      `${copy}?files=true&x=1`,
      `${copy}/x?files=true`,
      `${ORIGIN}/api/v1/account?files=true`,
    ]) {
      expect(check(call({ page, url: other })), other).toEqual(strict);
    }
  });

  it('lets the page without an account say how long a text is there, and nothing else', () => {
    const url = `${ORIGIN}/api/v1/anonymous-site/text`;
    const page = `${ORIGIN}/upload`;
    for (const lifetime of ['1h', '1d', '7d', '30d']) {
      expect(check(call({ url: `${url}?lifetime=${lifetime}`, method: 'PUT', page }))).toEqual([]);
    }
    for (const wrong of [
      { url: `${url}?lifetime=2d`, method: 'PUT', page },
      { url: `${url}?lifetime=1d&x=1`, method: 'PUT', page },
      { url: `${url}?x=?lifetime=1d`, method: 'PUT', page },
      { url: `${url}?lifetime=1d`, method: 'POST', page },
      { url: `${url}/x?lifetime=1d`, method: 'PUT', page },
      { url: `${url}?lifetime=1d`, method: 'PUT', page: `${ORIGIN}/account/upload` },
    ]) {
      expect(check(call(wrong)), wrong.url).not.toEqual([]);
    }
  });

  it('lets the account page end the edit links with all sessions, and nothing wider', () => {
    const strict = ['method', 'body', 'path'];
    const page = `${ORIGIN}/account`;
    const sessions = `${ORIGIN}/api/v1/auth/sessions`;
    const url = `${sessions}?end_edit_links=true`;
    const method = 'DELETE';
    expect(check(call({ page, url, method }))).toEqual([]);
    expect(check(call({ page, url, method }), false)).toEqual(strict);
    expect(check(call({ page, url, method: 'POST' }))).toEqual(strict);
    for (const other of ['/account/texts', '/account/data', '/admin', '/tools/base64']) {
      expect(check(call({ page: `${ORIGIN}${other}`, url, method })), other).toEqual(strict);
    }
    for (const other of [
      `${sessions}?end_edit_links=false`,
      `${url}&x=1`,
      `${sessions}?revoke_tokens=true`,
      `${sessions}/x?end_edit_links=true`,
      `${ORIGIN}/api/v1/auth/session?end_edit_links=true`,
    ]) {
      expect(check(call({ page, url: other, method })), other).toEqual(strict);
    }
  });

  it('lets the page of the accounts sign a person out with what goes along, and nothing wider', () => {
    const strict = ['method', 'body', 'path'];
    const page = `${ORIGIN}/admin/users`;
    const sessions = `${ORIGIN}/api/v1/admin/users/bob.b-1/sessions`;
    const method = 'DELETE';
    for (const query of [
      '?revoke_tokens=true',
      '?end_edit_links=true',
      '?revoke_tokens=true&end_edit_links=true',
    ]) {
      const url = `${sessions}${query}`;
      expect(check(call({ page, url, method })), query).toEqual([]);
      expect(check(call({ page, url, method }), false), query).toEqual(strict);
      expect(check(call({ page, url, method: 'POST' })), query).toEqual(strict);
      for (const other of ['/account', '/account/sessions', '/admin', '/tools/base64']) {
        expect(check(call({ page: `${ORIGIN}${other}`, url, method })), other).toEqual(strict);
      }
    }
    for (const other of [
      `${sessions}?revoke_tokens=false`,
      `${sessions}?revoke_tokens=true&x=1`,
      `${sessions}?dry_run=true`,
      `${sessions}/x?revoke_tokens=true`,
      `${ORIGIN}/api/v1/admin/users/bob?revoke_tokens=true`,
      `${ORIGIN}/api/v1/x/api/v1/admin/users/bob/sessions?revoke_tokens=true`,
    ]) {
      expect(check(call({ page, url: other, method })), other).toEqual(strict);
    }
  });

  it('lets the page of the own tokens ask for a dry run of those, and nothing wider', () => {
    const strict = ['method', 'body', 'path'];
    const page = `${ORIGIN}/account/tokens`;
    const own = `${ORIGIN}/api/v1/tokens`;
    for (const [method, path] of [
      ['DELETE', ''],
      ['DELETE', '/nightly.1'],
      ['PUT', '/nightly.1'],
      ['POST', '/nightly.1/rotate'],
    ] as const) {
      const url = `${own}${path}?dry_run=true`;
      expect(check(call({ page, url, method })), path).toEqual([]);
      expect(check(call({ page, url, method }), false), path).toEqual(strict);
      expect(check(call({ page, url: `${url}&x=1`, method })), path).toEqual(strict);
      expect(check(call({ page, url, method: 'GET', body: null })), path).toEqual(['path']);
      for (const other of ['/account', '/account/tokens/x', '/admin/tokens', '/tools/base64']) {
        expect(check(call({ page: `${ORIGIN}${other}`, url, method })), other).toEqual(strict);
      }
    }
    for (const path of [
      '/tokens/',
      '/tokens/a/rotate/x',
      '/tokens/a/other',
      '/tokens/A',
      '/tokens/a%20b',
      '/x/tokens',
      '/tokensx',
      '/settings/signup',
      '/admin/users/a/tokens/b',
      '/account/password',
    ]) {
      const url = `${ORIGIN}/api/v1${path}?dry_run=true`;
      expect(check(call({ page, url, method: 'DELETE' })), path).toEqual(strict);
    }
  });

  it('lets the page of the accounts filter their list, and nothing wider', () => {
    const page = `${ORIGIN}/admin/users`;
    const list = `${ORIGIN}/api/v1/admin/users`;
    const search = (url: string, more: Partial<RecordedRequest> = {}): Rule[] =>
      check(call({ page, url, method: 'GET', body: null, ...more }));
    for (const query of [
      '',
      '?search=a%26b',
      `?search=${'a'.repeat(254)}`,
      '?role=user',
      '?state=active',
      '?after=bob.1',
      '?search=x&role=admin&state=disabled&after=bob',
    ]) {
      expect(search(`${list}${query}`), query).toEqual([]);
    }
    for (const query of [
      '?search=',
      `?search=${'a'.repeat(255)}`,
      '?role=admins',
      '?state=xactive',
      '?after=a%20b',
      '?limit=1',
      '?search=a&search=b',
      '?role=user&d=x',
    ]) {
      expect(search(`${list}${query}`), query).toEqual(['path']);
    }
    expect(search(`${list}/bob?search=x`)).toEqual(['path']);
    expect(search(`${list}?search=x`, { page: `${ORIGIN}/admin/tokens` })).toEqual(['path']);
    expect(search(`${list}?search=x`, { method: 'PUT' })).toEqual(['method', 'path']);
    // A dry run of one account.
    const dry = `${list}/bob?dry_run=true`;
    expect(search(dry, { method: 'PUT' })).toEqual([]);
    expect(search(dry)).toEqual(['path']);
    expect(search(`${list}?dry_run=true`, { method: 'PUT' })).toEqual(['method', 'path']);
    expect(search(`${list}/bob/x?dry_run=true`, { method: 'PUT' })).toEqual(['method', 'path']);
  });

  it('lets the pages of the usage turn their lists, and nothing wider', () => {
    const own = `${ORIGIN}/account/usage`;
    const all = `${ORIGIN}/admin/usage`;
    const sites = `${ORIGIN}/api/v1/sites`;
    const accounts = `${ORIGIN}/api/v1/admin/usage`;
    const turn = (page: string, url: string, method = 'GET'): Rule[] =>
      check(call({ page, url, method, body: null }));
    expect(turn(own, `${sites}?after=12`)).toEqual([]);
    expect(turn(`${ORIGIN}/account/texts`, `${sites}?after=12`)).toEqual([]);
    expect(turn(`${ORIGIN}/edit`, `${sites}?after=12`)).toEqual(['path']);
    expect(turn(all, `${accounts}?after=4096-backup-bot.2`)).toEqual([]);
    for (const query of ['?after=', '?after=x', '?after=1&after=2', '?limit=1', '?after=1&x=1']) {
      expect(turn(own, `${sites}${query}`), query).toEqual(['path']);
      expect(turn(all, `${accounts}${query}`), query).toEqual(['path']);
    }
    expect(turn(all, `${sites}?after=12`)).toEqual(['path']);
    expect(turn(own, `${accounts}?after=1-bob`)).toEqual(['path']);
    expect(turn(own, `${sites}/x?after=12`)).toEqual(['path']);
    expect(turn(own, `${sites}?after=12`, 'PUT')).toEqual(['method', 'path']);
  });

  it('lets the page of the reports pick and turn its lists, and nothing wider', () => {
    const page = `${ORIGIN}/admin/reports`;
    const reports = `${ORIGIN}/api/v1/admin/reports`;
    const blocks = `${ORIGIN}/api/v1/admin/site-blocks`;
    const turn = (url: string, from = page, method = 'GET'): Rule[] =>
      check(call({ page: from, url, method, body: null }));
    for (const query of ['?state=open', '?state=handled', '?state=open&after=12']) {
      expect(turn(`${reports}${query}`), query).toEqual([]);
    }
    expect(turn(`${blocks}?after=12`)).toEqual([]);
    for (const query of [
      '?state=',
      '?state=opened',
      '?state=xopen',
      '?after=x',
      '?after=',
      '?note=1',
    ]) {
      expect(turn(`${reports}${query}`), query).toEqual(['path']);
    }
    expect(turn(`${blocks}?state=open`)).toEqual(['path']);
    expect(turn(`${reports}/1?state=open`)).toEqual(['path']);
    expect(turn(`${blocks}/1?after=1`)).toEqual(['path']);
    expect(turn(`${reports}?state=open`, `${ORIGIN}/admin/usage`)).toEqual(['path']);
    expect(turn(`${reports}?state=open`, page, 'PUT')).toEqual(['method', 'path']);
  });

  it('lets the page of the upload list the sites and send an archive, and nothing wider', () => {
    const page = `${ORIGIN}/account/upload`;
    const sites = `${ORIGIN}/api/v1/sites`;
    const archive = `${sites}/example.org/garden/archive`;
    const send = (url: string, more: Partial<RecordedRequest> = {}): Rule[] =>
      check(call({ page, url, method: 'POST', resourceType: 'xhr', ...more }));
    expect(send(archive)).toEqual([]);
    expect(send(`${sites}?after=12`, { method: 'GET', resourceType: 'fetch', body: null })).toEqual(
      [],
    );
    for (const [url, more] of [
      [`${archive}?x=1`, {}],
      [`${archive}/x`, {}],
      [`${sites}/example.org/garden`, {}],
      [archive, { page: `${ORIGIN}/account/usage` }],
      [archive, { page: `${ORIGIN}/tools/base64` }],
      [archive, { method: 'PUT' }],
      [archive, { resourceType: 'beacon' }],
    ] as const) {
      expect(send(url, more), url).toContain('path');
    }
  });

  it('lets the page of the audit log filter it, and nothing wider', () => {
    const page = `${ORIGIN}/admin/audit`;
    const log = `${ORIGIN}/api/v1/admin/audit`;
    const search = (url: string, more: Partial<RecordedRequest> = {}): Rule[] =>
      check(call({ page, url, method: 'GET', body: null, ...more }));
    const time = '2026-12-01T00%3A00%3A00Z';
    for (const query of [
      '',
      '?after=12',
      '?actor=user%3A7&action=user.disabled&kind=admin%3Ausers&key=a%26b&category=security',
      `?from=${time}&until=${time}&after=1`,
    ]) {
      expect(search(`${log}${query}`), query).toEqual([]);
    }
    for (const query of [
      '?actor=',
      `?key=${'a'.repeat(257)}`,
      '?action=a%20b',
      '?kind=a%20b',
      '?category=other',
      '?from=yesterday',
      `?until=${time}x`,
      '?after=x',
      '?limit=1',
      '?after=1&after=2',
      '?search=a',
    ]) {
      expect(search(`${log}${query}`), query).toEqual(['path']);
    }
    expect(search(`${log}/1?after=1`)).toEqual(['path']);
    expect(search(`${log}?after=1`, { page: `${ORIGIN}/admin/users` })).toEqual(['path']);
    expect(search(`${log}?after=1`, { method: 'DELETE' })).toEqual(['method', 'path']);
    expect(search(`${ORIGIN}/api/v1/admin/users?after=bob`)).toEqual(['path']);
  });

  it('keeps the content rule: a watched file is found there too', () => {
    const file = noise(300, 13);
    const leak = call({ body: file });
    expect(rules(inspect(leak, ORIGIN, fileNeedles(file), new Navigations(), true))).toEqual([
      'content',
    ]);
  });

  it('never covers a page, whose address follows its own rule', () => {
    expect(
      check(
        call({
          url: `${ORIGIN}/login?password=x`,
          method: 'GET',
          body: null,
          resourceType: 'document',
        }),
      ),
    ).toEqual(['query']);
  });
});

describe('Navigations', () => {
  it('counts the document requests of the pages, per URL, and nothing else', () => {
    const page = (url: string, resourceType = 'document'): RecordedRequest =>
      request({ url, resourceType });
    const made = Navigations.of([
      page(`${ORIGIN}/a`),
      page(`${ORIGIN}/a`),
      page(`${ORIGIN}/b`),
      page(`${ORIGIN}/c`, 'fetch'),
      request({ url: `${ORIGIN}/d`, resourceType: 'document', serviceWorker: true }),
    ]);
    expect(made.take(`${ORIGIN}/a`)).toBe(true);
    expect(made.take(`${ORIGIN}/a`)).toBe(true);
    expect(made.take(`${ORIGIN}/a`)).toBe(false);
    expect(made.take(`${ORIGIN}/b`)).toBe(true);
    expect(made.take(`${ORIGIN}/b`)).toBe(false);
    expect(made.take(`${ORIGIN}/c`)).toBe(false);
    expect(made.take(`${ORIGIN}/d`)).toBe(false);
  });

  it('starts empty, and a URL differs from its prefixes and its query forms', () => {
    const made = new Navigations();
    expect(made.take(`${ORIGIN}/a`)).toBe(false);
    made.add(`${ORIGIN}/a`);
    expect(made.take(`${ORIGIN}/a/`)).toBe(false);
    expect(made.take(`${ORIGIN}/a?x=1`)).toBe(false);
    expect(made.take(`${ORIGIN}/a`)).toBe(true);
  });
});

describe('what the end-to-end server received', () => {
  function served(overrides: Partial<ServedRequest> = {}): ServedRequest {
    return {
      method: 'GET',
      target: '/assets/a.js',
      headers: { host: '127.0.0.1:4173', 'sec-fetch-dest': 'empty' },
      body: Buffer.alloc(0),
      ...overrides,
    };
  }
  /** The headers of a request with this `Sec-Fetch-Dest` (none when undefined), to this host (none when null). */
  const dest = (
    value: string | undefined,
    host: string | null = '127.0.0.1:4173',
  ): Pick<ServedRequest, 'headers'> => ({
    headers: {
      ...(host === null ? {} : { host }),
      ...(value === undefined ? {} : { 'sec-fetch-dest': value }),
    },
  });

  it('reads the sender and the type from the browser-set Sec-Fetch-Dest header', () => {
    expect(recordedFromServer(served(dest('document')), ORIGIN)).toMatchObject({
      resourceType: 'document',
      serviceWorker: false,
    });
    expect(recordedFromServer(served(dest('serviceworker')), ORIGIN)).toMatchObject({
      resourceType: 'script',
      serviceWorker: true,
    });
    for (const value of ['empty', 'script', 'worker', 'iframe', 'image', undefined]) {
      expect(recordedFromServer(served(dest(value)), ORIGIN), String(value)).toMatchObject({
        resourceType: 'fetch',
        serviceWorker: true,
      });
    }
  });

  it('builds the URL from the address the request was sent to, and keeps method, headers and body', () => {
    const body = Buffer.from('payload');
    const recorded = recordedFromServer(
      served({ method: 'POST', target: '/x?y=1', body, ...dest('empty') }),
      ORIGIN,
    );
    expect(recorded).toMatchObject({
      url: `${ORIGIN}/x?y=1`,
      method: 'POST',
      headers: { host: '127.0.0.1:4173', 'sec-fetch-dest': 'empty' },
    });
    expect(recorded.body).toBe(body);
    // Without a Host header the app origin stands in; another Host is another origin.
    expect(recordedFromServer(served(dest('empty', null)), ORIGIN).url).toBe(
      `${ORIGIN}/assets/a.js`,
    );
    expect(recordedFromServer(served(dest('empty', 'other.example')), ORIGIN).url).toBe(
      'http://other.example/assets/a.js',
    );
    // A request in absolute form (to a proxy) is taken as it is.
    expect(
      recordedFromServer(served({ target: 'http://other.example/p', ...dest('empty') }), ORIGIN)
        .url,
    ).toBe('http://other.example/p');
  });

  it('lets the rules decide, both ways', () => {
    const check = (overrides: Partial<ServedRequest>): Rule[] =>
      rules(inspect(recordedFromServer(served(overrides), ORIGIN), ORIGIN));
    expect(check({})).toEqual([]);
    // The worker script: only the browser's own fetch of it, without a query.
    expect(check({ target: '/sw.js', ...dest('serviceworker') })).toEqual([]);
    expect(check({ target: '/sw.js', ...dest('empty') })).toEqual(['path']);
    expect(check({ target: '/sw.js', ...dest('script') })).toEqual(['path']);
    expect(check({ target: '/sw.js?v=1', ...dest('serviceworker') })).toEqual(['path']);
    // The shell page: without a query.
    expect(check({ target: '/', ...dest('empty') })).toEqual([]);
    expect(check({ target: '/?d=1', ...dest('empty') })).toEqual(['path']);
    // Every other rule.
    expect(check({ method: 'POST' })).toEqual(['method']);
    expect(check({ method: 'POST', body: Buffer.from('x') })).toEqual(['method', 'body']);
    expect(check({ target: '/assets/a.js?d=1' })).toEqual(['query']);
    expect(check({ target: '/__leak' })).toEqual(['path']);
    expect(check(dest('empty', 'other.example'))).toEqual(['origin']);
    // A navigation of the browser is a document request, as for the page.
    expect(check({ target: '/tools/base64', ...dest('document') })).toEqual([]);
    expect(check({ target: '/tools?category=pdf', ...dest('document') })).toEqual([]);
    expect(check({ target: '/?d=1', ...dest('document') })).toEqual(['query']);
    expect(check({ target: '/tools?category=pdf&d=1', ...dest('document') })).toEqual(['query']);
    expect(check({ method: 'POST', target: '/tools/base64', ...dest('document') })).toEqual([
      'method',
    ]);
  });

  it('finds watched file content in the target, the headers and the body', () => {
    const file = noise(300, 13);
    const needles = fileNeedles(file);
    const found = (overrides: Partial<ServedRequest>): Rule[] =>
      rules(inspect(recordedFromServer(served(overrides), ORIGIN), ORIGIN, needles));
    expect(found({ target: `/assets/a.js?d=${file.toString('hex')}` })).toContain('content');
    expect(found({ body: file, method: 'POST' })).toContain('content');
    expect(found({ headers: { host: '127.0.0.1:4173', 'x-t': file.toString('hex') } })).toContain(
      'content',
    );
    expect(found({})).toEqual([]);
  });
});

describe('ignored hosts', () => {
  it('reads a comma separated list, trimmed, lowercase, without empty entries', () => {
    expect(ignoredHosts(' A.example , ,b.example')).toEqual(['a.example', 'b.example']);
    expect(ignoredHosts('')).toEqual([]);
    expect(ignoredHosts(undefined)).toEqual([]);
  });

  it('matches the host and its subdomains, not a host that merely ends the same way', () => {
    const hosts = ['av.example'];
    expect(isIgnoredHost('av.example', hosts)).toBe(true);
    expect(isIgnoredHost('ff.av.example', hosts)).toBe(true);
    expect(isIgnoredHost('FF.AV.EXAMPLE', hosts)).toBe(true);
    expect(isIgnoredHost('notav.example', hosts)).toBe(false);
    expect(isIgnoredHost('av.example.invalid', hosts)).toBe(false);
    expect(isIgnoredHost('av.example', [])).toBe(false);
  });
});

type Listener = (value: never) => void;

/** The two events of a browser context the recorder listens to. */
class FakeContext {
  readonly listeners = new Map<string, Set<Listener>>();

  on(event: string, listener: Listener): this {
    const set = this.listeners.get(event) ?? new Set<Listener>();
    set.add(listener);
    this.listeners.set(event, set);
    return this;
  }

  off(event: string, listener: Listener): this {
    this.listeners.get(event)?.delete(listener);
    return this;
  }

  emit(event: string, value: unknown): void {
    for (const listener of this.listeners.get(event) ?? []) {
      (listener as (value: unknown) => void)(value);
    }
  }
}

function fakeRequest(recorded: RecordedRequest): Request {
  return {
    url: () => recorded.url,
    method: () => recorded.method,
    resourceType: () => recorded.resourceType,
    headers: () => recorded.headers,
    postDataBuffer: () => recorded.body,
    serviceWorker: () => (recorded.serviceWorker ? {} : null),
    frame: () => {
      if (recorded.serviceWorker) {
        throw new Error('Service Worker requests do not have an associated frame.');
      }
      return { page: () => ({ url: () => recorded.page ?? '' }) };
    },
  } as unknown as Request;
}

describe('NetworkRecorder', () => {
  function setup(ignored: readonly string[] = []): {
    context: FakeContext;
    recorder: NetworkRecorder;
  } {
    const context = new FakeContext();
    return {
      context,
      recorder: new NetworkRecorder(context as unknown as BrowserContext, ORIGIN, ignored),
    };
  }

  it('records what a context requests and is clean for own assets', () => {
    const { context, recorder } = setup();
    context.emit('request', fakeRequest(request()));
    expect(recorder.requests).toHaveLength(1);
    expect(recorder.violations()).toEqual([]);
    expect(() => {
      recorder.assertClean();
    }).not.toThrow();
  });

  it('fails assertClean with every violation in the message', () => {
    const { context, recorder } = setup();
    context.emit('request', fakeRequest(request({ method: 'POST', body: Buffer.from('x') })));
    expect(() => {
      recorder.assertClean();
    }).toThrow(/the page sent something it must not:\n\[method\].*\n\[body\]/);
  });

  it('looks for the bytes of watched files only, and from the moment they are watched', () => {
    const { context, recorder } = setup();
    const file = noise(300, 11);
    const leaking = request({ url: `${ORIGIN}/assets/a.js?d=${file.toString('hex')}` });
    context.emit('request', fakeRequest(leaking));
    expect(rules(recorder.violations())).toEqual(['query']);
    recorder.watch(file);
    expect(rules(recorder.violations())).toEqual(['query', 'content']);
  });

  it('records who sent a request, and lets the worker pass on only the navigations the pages made', () => {
    const { context, recorder } = setup();
    const forwarded = { url: `${ORIGIN}/tools/base64`, resourceType: 'fetch', serviceWorker: true };
    context.emit('request', fakeRequest(request(forwarded)));
    expect(recorder.requests[0]?.serviceWorker).toBe(true);
    expect(rules(recorder.violations())).toEqual(['path']);
    // A document request of the worker itself does not count as a navigation of the page.
    context.emit('request', fakeRequest(request({ ...forwarded, resourceType: 'document' })));
    expect(rules(recorder.violations())).toEqual(['path', 'path']);
    context.emit(
      'request',
      fakeRequest(request({ url: `${ORIGIN}/tools/base64`, resourceType: 'document' })),
    );
    expect(recorder.requests[2]?.serviceWorker).toBe(false);
    // The navigation covers the worker's `fetch` of it (its own `document` request stays a violation).
    expect(rules(recorder.violations())).toEqual(['path']);
    expect(recorder.violations()[0]?.detail).toContain('(document, sent by the service worker)');
    // One navigation, one pass-through: a repeat is a violation until the page navigates again.
    context.emit('request', fakeRequest(request(forwarded)));
    expect(rules(recorder.violations())).toEqual(['path', 'path']);
    context.emit(
      'request',
      fakeRequest(request({ url: `${ORIGIN}/tools/base64`, resourceType: 'document' })),
    );
    expect(rules(recorder.violations())).toEqual(['path']);
  });

  it('knows which page made a request, and lets the account pages call the API on request', () => {
    const { context, recorder } = setup();
    const url = `${ORIGIN}/api/v1/auth/session`;
    const emit = (page?: string, serviceWorker = false): void => {
      context.emit(
        'request',
        fakeRequest(request({ url, resourceType: 'fetch', page, serviceWorker })),
      );
    };
    emit(`${ORIGIN}/account`);
    expect(rules(recorder.violations())).toEqual(['path']);
    recorder.allowAccountApi();
    expect(recorder.violations()).toEqual([]);
    emit(`${ORIGIN}/tools/base64`);
    emit();
    emit(`${ORIGIN}/account`, true);
    expect(recorder.requests.map((made) => made.page)).toEqual([
      `${ORIGIN}/account`,
      `${ORIGIN}/tools/base64`,
      undefined,
      undefined,
    ]);
    expect(rules(recorder.violations())).toEqual(['path', 'path', 'path']);
  });

  it('counts a WebSocket of any page as a violation', () => {
    const { context, recorder } = setup();
    const listeners = new Map<string, (value: WebSocket) => void>();
    const page = {
      on: (event: string, listener: (value: WebSocket) => void): void => {
        listeners.set(event, listener);
      },
    } as unknown as Page;
    context.emit('page', page);
    listeners.get('websocket')?.({ url: () => 'wss://collector.example.invalid/' } as WebSocket);
    expect(recorder.violations()).toEqual([
      {
        rule: 'websocket',
        url: 'wss://collector.example.invalid/',
        detail: 'a WebSocket was opened',
      },
    ]);
  });

  it('leaves out requests to ignored hosts, and only those', () => {
    const { context, recorder } = setup(['av.example']);
    context.emit(
      'request',
      fakeRequest(request({ url: 'http://ff.av.example/x', method: 'POST' })),
    );
    expect(recorder.requests).toHaveLength(0);
    context.emit(
      'request',
      fakeRequest(request({ url: 'http://other.example/x', method: 'POST' })),
    );
    expect(recorder.requests).toHaveLength(1);
    expect(rules(recorder.violations())).toContain('origin');
  });

  describe('with the log of the server it runs against', () => {
    const HOST = { host: '127.0.0.1:4173' };
    function served(overrides: Partial<ServedRequest>): ServedRequest {
      return {
        method: 'GET',
        target: '/assets/a.js',
        headers: { ...HOST, 'sec-fetch-dest': 'empty' },
        body: Buffer.alloc(0),
        ...overrides,
      };
    }
    function withLog(log: ServedRequest[]): { context: FakeContext; recorder: NetworkRecorder } {
      const context = new FakeContext();
      return {
        context,
        recorder: new NetworkRecorder(context as unknown as BrowserContext, ORIGIN, [], () => log),
      };
    }

    it('has nothing to add without a log', () => {
      const { recorder } = setup();
      expect(recorder.serverViolations()).toEqual([]);
    });

    it('checks what reached the server, also what the browser never reported', () => {
      const log: ServedRequest[] = [served({})];
      const { recorder } = withLog(log);
      expect(recorder.requests).toHaveLength(0);
      expect(recorder.violations()).toEqual([]);
      log.push(served({ method: 'POST', target: '/__leak', body: Buffer.from('secret') }));
      expect(rules(recorder.serverViolations())).toEqual(['method', 'body', 'path']);
      expect(
        recorder.serverViolations().every((v) => v.detail.endsWith('; reached the server')),
      ).toBe(true);
      expect(recorder.browserViolations()).toEqual([]);
      expect(() => {
        recorder.assertClean();
      }).toThrow(/\[method\] .*reached the server/);
    });

    it('looks for the bytes of watched files in what reached the server', () => {
      const file = noise(300, 17);
      const log = [served({ target: `/assets/a.js?d=${file.toString('base64url')}` })];
      const { recorder } = withLog(log);
      expect(rules(recorder.violations())).toEqual(['query']);
      recorder.watch(file);
      expect(rules(recorder.violations())).toEqual(['query', 'content']);
    });

    it('reports a leak of the worker in both records when the browser saw it, too', () => {
      const log = [served({ method: 'POST', target: '/__leak', body: Buffer.from('x') })];
      const { context, recorder } = withLog(log);
      context.emit(
        'request',
        fakeRequest(
          request({
            url: `${ORIGIN}/__leak`,
            method: 'POST',
            body: Buffer.from('x'),
            resourceType: 'fetch',
            serviceWorker: true,
          }),
        ),
      );
      expect(rules(recorder.browserViolations())).toEqual(['method', 'body', 'path']);
      expect(rules(recorder.serverViolations())).toEqual(['method', 'body', 'path']);
      expect(rules(recorder.violations())).toHaveLength(6);
    });

    it('lets the worker pass a navigation on once, in the server log as in the browser record', () => {
      const page = request({ url: `${ORIGIN}/tools/base64`, resourceType: 'document' });
      const pass = served({
        target: '/tools/base64',
        headers: { ...HOST, 'sec-fetch-dest': 'empty', 'sec-fetch-mode': 'navigate' },
      });
      const log = [pass];
      const { context, recorder } = withLog(log);
      // The server saw a pass-through no page navigation explains.
      expect(rules(recorder.serverViolations())).toEqual(['path']);
      context.emit('request', fakeRequest(page));
      expect(recorder.serverViolations()).toEqual([]);
      // Chromium's record holds the worker's request as well: each record counts for itself.
      context.emit(
        'request',
        fakeRequest(request({ ...page, resourceType: 'fetch', serviceWorker: true })),
      );
      expect(recorder.violations()).toEqual([]);
      // A second pass-through of the same navigation is not covered, in either record.
      log.push(pass);
      context.emit(
        'request',
        fakeRequest(request({ ...page, resourceType: 'fetch', serviceWorker: true })),
      );
      expect(rules(recorder.serverViolations())).toEqual(['path']);
      expect(rules(recorder.browserViolations())).toEqual(['path']);
      // A second navigation covers it again.
      context.emit('request', fakeRequest(page));
      expect(recorder.violations()).toEqual([]);
    });

    it('reads the log afresh at every check', () => {
      const log: ServedRequest[] = [];
      const { recorder } = withLog(log);
      expect(recorder.violations()).toEqual([]);
      log.push(served({ target: '/collect' }));
      expect(rules(recorder.violations())).toEqual(['path']);
    });
  });

  it('stops listening on dispose', () => {
    const { context, recorder } = setup();
    recorder.dispose();
    context.emit('request', fakeRequest(request({ method: 'POST' })));
    expect(recorder.requests).toHaveLength(0);
    expect([...context.listeners.values()].every((set) => set.size === 0)).toBe(true);
  });
});

describe('createA11yGate', () => {
  it('is off without a runner: checking does nothing', async () => {
    const gate = createA11yGate();
    expect(gate.enabled).toBe(false);
    await expect(gate.check({} as Page, 'home')).resolves.toBeUndefined();
  });

  it('runs the runner with the page and the label when there is one', async () => {
    const runner = vi.fn(() => Promise.resolve());
    const gate = createA11yGate(runner);
    const page = {} as Page;
    expect(gate.enabled).toBe(true);
    await gate.check(page, 'tools');
    expect(runner).toHaveBeenCalledExactlyOnceWith(page, 'tools');
  });

  it('passes a violation of the runner on', async () => {
    const gate = createA11yGate(() => Promise.reject(new Error('1 violation')));
    await expect(gate.check({} as Page, 'x')).rejects.toThrow('1 violation');
  });
});
