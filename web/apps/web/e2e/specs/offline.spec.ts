import type { BrowserContext, Page, Route } from '@playwright/test';
import { sampleFile } from '../support/files.ts';
import { expect, test } from '../support/fixtures.ts';
import { appHeaders } from '../../scripts/app-headers.ts';
import {
  cachedPaths,
  cacheNames,
  serveBuildCopy,
  waitForServiceWorker,
  type BuildCopy,
} from '../support/service-worker.ts';

// The offline service worker (T-25b, #190, ADR 0017) in the built app: what a first visit caches,
// what works without a network afterwards, how a new build replaces the old cache, that it runs
// under a strict CSP, and that the privacy check sees what the worker itself sends.
//
// "Without a network" is real: these tests run against their own copy of the build on their own
// server (`serveBuildCopy`) and stop it. Playwright's offline emulation does not reach a service
// worker in Firefox, and a stopped server needs no emulation in either browser. The privacy check
// covers every test, against the origin of that server.
//
// Firefox did not report a service worker's own requests to Playwright 1.65.1 (Chromium does). The
// server's log closes that gap (`serverLog`): the privacy check applies to every request that reached
// the server, in both browsers, so what the worker really sends in Firefox is checked too.

const BASE64_EXAMPLE = 'SGVsbG8sIHN0dWZmY2xvdWQh';

let copy: BuildCopy | undefined;

test.use({
  // eslint-disable-next-line no-empty-pattern
  baseURL: async ({}, use) => {
    copy = await serveBuildCopy();
    await use(copy.origin);
    await copy.close();
    copy = undefined;
  },
  // Read when the check runs, which is before the copy is removed (`net` depends on `baseURL`); the
  // log outlives `stop()`.
  // eslint-disable-next-line no-empty-pattern
  serverLog: async ({}, use) => {
    await use(() => server().requests());
  },
});

function server(): BuildCopy {
  if (copy === undefined) {
    throw new Error('the build copy is not running');
  }
  return copy;
}

async function openHome(page: Page): Promise<void> {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Your stuff, in your cloud.');
}

async function openBase64(page: Page): Promise<void> {
  await page.goto('/tools/base64');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Base64 encoder and decoder' }),
  ).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Result', exact: true })).toHaveValue(
    BASE64_EXAMPLE,
  );
}

async function ownCache(page: Page): Promise<string> {
  const names = (await cacheNames(page)).filter((name) => name.startsWith('stuffcloud-'));
  expect(names).toHaveLength(1);
  return names[0] ?? '';
}

/** Stops the server and proves the network is gone for the worker too. */
async function goOffline(page: Page): Promise<void> {
  await server().stop();
  expect(
    await page.evaluate(() =>
      fetch('/assets/not-in-any-cache.js').then(
        () => 'answered',
        () => 'failed',
      ),
    ),
  ).toBe('failed');
}

test.describe('offline use', () => {
  test('a first visit precaches the shell and activates the worker', async ({ page }) => {
    await openHome(page);
    await waitForServiceWorker(page);
    const cache = await ownCache(page);
    expect(cache).toMatch(/^stuffcloud-[0-9a-f]{16}$/);
    const paths = await cachedPaths(page, cache);
    expect(paths).toContain('/');
    for (const pattern of [
      /^\/assets\/index-[\w-]+\.js$/,
      /^\/assets\/Home-[\w-]+\.js$/,
      /^\/assets\/Tools-[\w-]+\.js$/,
      /^\/assets\/NotFound-[\w-]+\.js$/,
      /\.css$/,
      /\.woff2$/,
      /^\/assets\/logo-[\w-]+\.svg$/,
    ]) {
      expect(
        paths.some((path) => pattern.test(path)),
        String(pattern),
      ).toBe(true);
    }
    // No tool before it is used, never an API path, the worker itself or another origin.
    expect(paths.some((path) => path.startsWith('/assets/Tool-'))).toBe(false);
    expect(paths.every((path) => path === '/' || path.startsWith('/assets/'))).toBe(true);
  });

  test('pages open while the worker takes over, however long that takes', async ({ page }) => {
    // Firefox now and then never answers `clients.claim()` (#381); here it never does, in both browsers. A
    // navigation waits until the worker is activated, so it must not wait for the claim.
    server().replace(
      'sw.js',
      (text) => `Clients.prototype.claim = () => new Promise(() => undefined);\n${text}`,
    );
    await openHome(page);
    await expect
      .poll(() =>
        page.evaluate(async () => {
          const registration = await navigator.serviceWorker.getRegistration();
          return registration?.active?.state ?? 'none';
        }),
      )
      .toMatch(/^activat(?:ing|ed)$/);
    await openBase64(page);
    // This page was opened through the worker, so it is the active one.
    await waitForServiceWorker(page);
  });

  test('the shell and a tool used online work without a network', async ({ page }) => {
    await openHome(page);
    await waitForServiceWorker(page);
    await openBase64(page);

    await goOffline(page);
    await openBase64(page);
    await page.getByRole('textbox', { name: 'Text to encode' }).fill('offline');
    await expect(page.getByRole('textbox', { name: 'Result', exact: true })).toHaveValue(
      Buffer.from('offline').toString('base64'),
    );
    // Every route is the cached shell page: the home page and the tools list work too.
    await openHome(page);
    await page.getByRole('link', { name: 'Open the tools' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Tools' })).toBeFocused();
  });

  test('a page never opened online still gets the shell', async ({ page }) => {
    await openHome(page);
    await waitForServiceWorker(page);
    await goOffline(page);
    await page.goto('/nowhere');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Nothing here');
  });

  test.describe('the pages about the server', () => {
    test.use({ legal: 'no-answer' });

    // Nobody has opened them before: they come with the shell (A-12, ADR 0044).
    test('can be read while the server is down', async ({ page }) => {
      await openHome(page);
      await waitForServiceWorker(page);
      await goOffline(page);
      await page.goto('/privacy');
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('Privacy');
      await expect(page.getByText('__Host-stuffcloud-session')).toBeVisible();
      await expect(page.getByRole('button', { name: 'Ask again' })).toBeVisible();
      await page.goto('/imprint');
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('Imprint and contact');
    });
  });

  test('the worker registers and takes over under the policy of the app', async ({
    page,
    refused,
  }) => {
    // The page, the script of the worker and the assets all come with the header set of the app
    // (docs/security/hosting.md, section 6.5): `worker-src` and `connect-src` allow the own origin only.
    const answer = await page.goto('/');
    expect(answer?.headers()['content-security-policy']).toBe(
      appHeaders()['Content-Security-Policy'],
    );
    await waitForServiceWorker(page);
    expect(refused).toEqual([]);
  });
});

test.describe('the API', () => {
  // The page calls the API by hand here, on the home page: that is what the check forbids.
  test.use({ enforcePrivacy: false });

  test('is never answered from a cache and never put into one', async ({ page }) => {
    await openHome(page);
    await waitForServiceWorker(page);
    const cache = await ownCache(page);
    // This server answers an API path with the index page, a `200` without `no-store`: an answer the
    // worker could store, so only its rule for `/api/` keeps it out.
    const ask = (path: string): Promise<string> =>
      page.evaluate(
        (target) =>
          fetch(target).then(
            (response) => String(response.status),
            () => 'failed',
          ),
        path,
      );
    const paths = ['/api/v1/auth/session', '/api/v1/features', '/api'];
    for (const path of paths) {
      expect(await ask(path), path).toBe('200');
      expect(await ask(path), `${path} again`).toBe('200');
    }
    // Every question reached the server ...
    for (const path of paths) {
      const asked = server()
        .requests()
        .filter((request) => request.target === path);
      expect(asked.length, path).toBeGreaterThanOrEqual(2);
    }
    // ... and nothing of it stayed, in any cache of the origin.
    for (const name of await cacheNames(page)) {
      expect((await cachedPaths(page, name)).filter((path) => path.startsWith('/api'))).toEqual([]);
    }
    expect(await cacheNames(page)).toEqual([cache]);
    await goOffline(page);
    for (const path of paths) {
      expect(await ask(path), `${path} offline`).toBe('failed');
    }
  });
});

test.describe('a new deployment', () => {
  test('replaces the old cache with the cache of the new build', async ({ page }) => {
    await openHome(page);
    await waitForServiceWorker(page);
    const oldId = (await ownCache(page)).slice('stuffcloud-'.length);
    const newId = 'feedfacecafebeef';
    expect(newId).not.toBe(oldId);

    // The next `/sw.js` is the same worker with another build id, as a new deployment would be.
    server().replace('sw.js', (script) => {
      expect(script.split(`"buildId":"${oldId}"`)).toHaveLength(2);
      return script.replace(`"buildId":"${oldId}"`, `"buildId":"${newId}"`);
    });
    await page.evaluate(async () => {
      const changed = new Promise<void>((done) => {
        navigator.serviceWorker.addEventListener(
          'controllerchange',
          () => {
            done();
          },
          { once: true },
        );
      });
      const registration = await navigator.serviceWorker.getRegistration();
      await registration?.update();
      await changed;
    });

    // The old cache is gone once the new worker is in charge, and the new one holds the shell.
    await expect.poll(() => cacheNames(page)).toEqual([`stuffcloud-${newId}`]);
    expect(await cachedPaths(page, `stuffcloud-${newId}`)).toContain('/');

    // The new cache serves the app without a network.
    await goOffline(page);
    await openHome(page);
  });
});

test.describe('the privacy check sees the service worker', () => {
  // The policy of the app would keep the worker from sending anything to another origin, so the answer for its
  // script, and only that one, comes without it.
  test.use({
    // eslint-disable-next-line no-empty-pattern
    baseURL: async ({}, use) => {
      copy = await serveBuildCopy({ withoutPolicy: '/sw.js' });
      await use(copy.origin);
      await copy.close();
      copy = undefined;
    },
  });

  // A test-only worker: the real `/sw.js` with a listener appended that sends what the page posts
  // to it, three ways. The check must report each request, as sent by the worker: in Chromium from
  // Playwright's own record and from the server's log, in Firefox (where Playwright does not report
  // the worker's requests) from the server's log alone.
  test.use({ enforcePrivacy: false });

  const LEAK = `
self.addEventListener('message', (event) => {
  const bytes = new Uint8Array(event.data);
  let text = '';
  for (const byte of bytes) text += String.fromCharCode(byte);
  const encoded = btoa(text).replace(/\\+/g, '-').replace(/\\//g, '_').replace(/=+$/, '');
  event.waitUntil(Promise.allSettled([
    fetch('/__leak', { method: 'POST', body: bytes }),
    fetch('/assets/x.js?d=' + encoded),
    fetch('https://collector.example.invalid/c'),
  ]).then(() => event.source.postMessage('sent')));
});
`;

  async function blockLeaks(context: BrowserContext, origin: string): Promise<void> {
    // Nothing leaves the machine: the other origin (a name that never resolves, `.invalid`) is cut
    // off where the browser's routing reaches the worker; the two own-origin requests go to the test
    // server itself, which answers `405` and `404` and keeps them in its log.
    await context.route(
      (url) => url.origin !== origin,
      (route: Route) => route.abort(),
    );
  }

  test('a leak through the worker fails the check', async ({
    page,
    context,
    baseURL,
    net,
    browserName,
  }) => {
    await blockLeaks(context, new URL(baseURL ?? '').origin);
    server().replace('sw.js', (script) => `${script}\n${LEAK}`);
    await openHome(page);
    await waitForServiceWorker(page);
    expect(net.violations()).toEqual([]);

    const file = sampleFile('secret.bin', 3_000, 0x55555555);
    net.watch(file.buffer);
    await page.evaluate(
      (bytes) =>
        new Promise<void>((done) => {
          navigator.serviceWorker.addEventListener('message', () => {
            done();
          });
          navigator.serviceWorker.controller?.postMessage(new Uint8Array(bytes).buffer);
        }),
      [...file.buffer],
    );

    // Both browsers: the server saw the three requests that can reach it, and the check names the
    // rules they broke (the request to the other origin never reaches the server).
    await expect.poll(() => net.serverViolations().length).toBeGreaterThanOrEqual(5);
    expect(
      server()
        .requests()
        .map((request) => request.target),
    ).toEqual(expect.arrayContaining(['/__leak', expect.stringMatching(/^\/assets\/x\.js\?d=/)]));
    const serverRules = new Set(net.serverViolations().map((violation) => violation.rule));
    for (const rule of ['method', 'body', 'path', 'query', 'content'] as const) {
      expect(serverRules, `rule ${rule} in the server's log`).toContain(rule);
    }
    expect(serverRules).not.toContain('origin');

    if (browserName === 'chromium') {
      // Chromium reports the worker's own requests, so the browser's record has all three.
      await expect.poll(() => net.browserViolations().length).toBeGreaterThanOrEqual(3);
      const leaks = net.requests.filter(
        (request) => request.serviceWorker && !request.url.endsWith('/sw.js'),
      );
      expect(leaks.map((request) => new URL(request.url).pathname)).toEqual(
        expect.arrayContaining(['/__leak', '/assets/x.js', '/c']),
      );
      const rules = new Set(net.browserViolations().map((violation) => violation.rule));
      for (const rule of ['method', 'body', 'path', 'query', 'origin', 'content'] as const) {
        expect(rules, `rule ${rule}`).toContain(rule);
      }
    } else {
      // Firefox does not report them: the server's log is what catches the leak there.
      expect(net.requests.filter((request) => request.serviceWorker)).toEqual([]);
      expect(net.browserViolations()).toEqual([]);
    }
    // The same call the suite makes at the end of every test would fail it here.
    expect(() => {
      net.assertClean();
    }).toThrow(/file content found/);
  });
});
