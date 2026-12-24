import type { BrowserContext, Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { sampleFile, type Sample } from '../support/files.ts';
import type { NetworkRecorder, Rule } from '../support/network.ts';
import { withoutPolicy } from '../support/policy.ts';
import { waitForServiceWorker } from '../support/service-worker.ts';

// SPEC 14: "no tool sends file content". Every test of the suite already fails when the page
// sends anything but `GET`s of its own assets (see `support/fixtures.ts`); the tests here run a
// tool on files, look for the bytes of those files in every request, and prove the check can fail.

async function waitUntilQuiet(page: Page): Promise<void> {
  await page.waitForLoadState('networkidle');
}

test.describe('a tool run sends no file content', () => {
  const files: readonly Sample[] = [
    sampleFile('one.bin', 3_000, 0x11111111),
    sampleFile('two.bin', 90_000, 0x22222222),
    sampleFile('three.bin', 20, 0x33333333),
  ];

  test('hashing files in workers only loads the tool and the worker script', async ({
    page,
    net,
  }) => {
    for (const file of files) {
      net.watch(file.buffer);
    }
    await page.goto('/tools/worker-lab');
    await expect(page.getByRole('heading', { level: 1, name: 'Worker lab' })).toBeVisible();
    // The offline worker precaches the shell (`/` among it) after load; let it finish first, so
    // that what follows is the tool run alone (ADR 0017).
    await waitForServiceWorker(page);
    const before = net.requests.length;

    await page.locator('input[type="file"]').setInputFiles([...files]);
    await expect(page.getByTestId('lab-status')).toHaveAttribute('data-status', 'done');
    await page.getByRole('button', { name: 'Download report' }).click();
    await waitUntilQuiet(page);

    // The recorder sees the worker script load (requests of workers are recorded too) ...
    expect(net.requests.map((request) => new URL(request.url).pathname)).toEqual(
      expect.arrayContaining([expect.stringMatching(/^\/assets\/worker-[\w-]+\.js$/)]),
    );
    // ... and during the run itself nothing but that left the page.
    const duringRun = net.requests.slice(before);
    for (const request of duringRun) {
      expect(request.method).toBe('GET');
      expect(new URL(request.url).pathname).toMatch(/^\/assets\//);
    }
    expect(net.violations()).toEqual([]);
  });

  test('every tool page opens without a request beyond the page and its own assets', async ({
    page,
    net,
  }) => {
    await page.goto('/tools');
    const hrefs = await page
      .getByRole('main')
      .getByRole('link')
      .evaluateAll((links) =>
        links
          .map((link) => link.getAttribute('href') ?? '')
          .filter((href) => href.startsWith('/tools/')),
      );
    expect(hrefs.length).toBeGreaterThanOrEqual(3);
    for (const href of hrefs) {
      await page.goto(href);
      await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    }
    await waitUntilQuiet(page);
    expect(net.violations()).toEqual([]);
  });
});

test.describe('the check can fail', () => {
  // `leaky-tool` breaks the promise five ways. These tests turn the privacy rules off for the
  // run and assert that they would have fired: a check that cannot fail proves nothing.
  test.use({ enforcePrivacy: false });

  interface Leak {
    readonly button: string;
    readonly done: string;
    readonly rules: readonly Rule[];
  }

  const leaks: readonly Leak[] = [
    { button: 'Leak by POST', done: 'sent post', rules: ['method', 'body', 'path', 'content'] },
    { button: 'Leak in a URL', done: 'sent query', rules: ['query', 'content'] },
    { button: 'Leak by beacon', done: 'sent beacon', rules: ['method', 'body', 'path', 'content'] },
  ];

  const workerLeak: Leak = {
    button: 'Leak from a worker',
    done: 'sent worker',
    rules: ['origin', 'content'],
  };

  /** The script of the worker that leaks. */
  const WORKER_SCRIPT = /^\/assets\/leak-worker-[\w-]+\.js$/;

  async function blockLeaks(context: BrowserContext, origin: string): Promise<void> {
    // Nothing really leaves the machine: own assets pass, everything else is cut off.
    await context.route(
      (url) =>
        url.origin !== origin || url.pathname === '/__leak' || url.pathname === '/assets/leak.js',
      (route) => route.abort(),
    );
  }

  async function runLeak(page: Page, net: NetworkRecorder, leak: Leak): Promise<void> {
    const file = sampleFile('secret.bin', 3_000, 0x44444444);
    net.watch(file.buffer);
    await page.goto('/tools/leaky-tool');
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(page.getByTestId('leak-status')).toHaveText('ready');
    await page.getByRole('button', { name: leak.button }).click();
    await expect(page.getByTestId('leak-status')).toHaveText(leak.done);
  }

  async function expectCaught(net: NetworkRecorder, leak: Leak): Promise<void> {
    await expect
      .poll(() => new Set(net.violations().map((violation) => violation.rule)).has('content'))
      .toBe(true);
    const rules = new Set(net.violations().map((violation) => violation.rule));
    for (const rule of leak.rules) {
      expect(rules, `rule ${rule}`).toContain(rule);
    }
    // The same call the suite makes at the end of every test would fail it here.
    expect(() => {
      net.assertClean();
    }).toThrow(/the page sent something it must not/);
    expect(() => {
      net.assertClean();
    }).toThrow(/file content found/);
  }

  for (const leak of leaks) {
    test(`${leak.button.toLowerCase()} is caught`, async ({ page, context, baseURL, net }) => {
      await blockLeaks(context, new URL(baseURL ?? '').origin);
      await runLeak(page, net, leak);
      await expectCaught(net, leak);
    });
  }

  test.describe('from a worker to another origin', () => {
    test.use({ serviceWorkers: 'block' });

    test('is caught when the policy does not stop it', async ({ page, context, baseURL, net }) => {
      await blockLeaks(context, new URL(baseURL ?? '').origin);
      await withoutPolicy(context, WORKER_SCRIPT);
      await runLeak(page, net, workerLeak);
      await expectCaught(net, workerLeak);
    });

    test('is stopped by the policy of the app', async ({ page, context, baseURL, net }) => {
      await blockLeaks(context, new URL(baseURL ?? '').origin);
      await runLeak(page, net, workerLeak);
      expect(net.requests.map((request) => new URL(request.url).pathname)).toEqual(
        expect.arrayContaining([expect.stringMatching(WORKER_SCRIPT)]),
      );
      net.assertClean();
    });
  });

  test.describe('in the address of a frame', () => {
    // Without the offline worker: once it controls the page it passes the frame's navigation on
    // with a request of its own, which breaks the `path` rule as well and would make the set of
    // rules depend on when the worker took over. Here the page's own request is what is checked.
    test.use({ serviceWorkers: 'block' });

    const frameLeak: Leak = {
      button: 'Leak in a page address',
      done: 'sent frame',
      rules: ['query'],
    };

    test('is stopped by the policy of the app', async ({
      page,
      context,
      baseURL,
      net,
      refused,
    }) => {
      await blockLeaks(context, new URL(baseURL ?? '').origin);
      await runLeak(page, net, frameLeak);
      await expect.poll(() => refused.map((entry) => entry.split(' ')[0])).toEqual(['frame-src']);
      refused.length = 0;
      net.assertClean();
    });

    test('data in the query string of a page address is caught without any file content', async ({
      page,
      context,
      baseURL,
      net,
    }) => {
      await blockLeaks(context, new URL(baseURL ?? '').origin);
      await withoutPolicy(context, /^\/tools\/leaky-tool$/);
      await runLeak(page, net, frameLeak);

      // The frame is a document request; the data is disguised, so only the `query` rule can see it.
      await expect
        .poll(() => net.violations().some((violation) => violation.rule === 'query'))
        .toBe(true);
      const found = net.violations();
      expect(found.map((violation) => violation.rule)).toEqual(['query']);
      expect(found[0]?.detail).toMatch(/^a document request carries a query string/);
      expect(() => {
        net.assertClean();
      }).toThrow(/a document request carries a query string/);
    });
  });

  test.describe('a tool that calls the API', () => {
    // Without the offline worker, for the same reason as above: the page's own request is checked.
    test.use({ serviceWorkers: 'block' });

    test('is caught, also in a test whose account pages may call it', async ({
      page,
      api,
      net,
    }) => {
      // The account pages may: nothing is wrong so far, and the mocked API has answered.
      await page.goto('/login');
      await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeVisible();
      await expect
        .poll(() => api.operations().sort())
        .toEqual(['GET /auth/session', 'GET /features', 'GET /settings/signup']);
      net.assertClean();

      // The same page load goes on to a tool, which sends the very same request.
      await page.getByRole('link', { name: 'Tools' }).first().click();
      await page.getByRole('link', { name: /^Leaky tool/ }).click();
      const file = sampleFile('secret.bin', 300, 0x44444444);
      await page.locator('input[type="file"]').setInputFiles(file);
      await expect(page.getByTestId('leak-status')).toHaveText('ready');
      net.assertClean();
      await page.getByRole('button', { name: 'Call the API' }).click();
      await expect(page.getByTestId('leak-status')).toHaveText('sent api');

      await expect.poll(() => api.operations()).toHaveLength(4);
      const found = net.violations();
      expect(found.map((violation) => violation.rule)).toEqual(['path']);
      expect(found[0]?.detail).toBe('/api/v1/auth/session is not under /assets/ (fetch)');
      expect(() => {
        net.assertClean();
      }).toThrow(/the page sent something it must not/);
    });

    test('is caught from a page opened on the tool directly', async ({ page, api, net }) => {
      await page.goto('/tools/leaky-tool');
      await page
        .locator('input[type="file"]')
        .setInputFiles(sampleFile('secret.bin', 300, 0x44444444));
      await page.getByRole('button', { name: 'Call the API' }).click();
      await expect.poll(() => api.operations()).toEqual(['GET /auth/session']);
      expect(net.violations().map((violation) => violation.rule)).toEqual(['path']);
    });
  });

  test('a clean run on the same tool is not flagged', async ({ page, context, baseURL, net }) => {
    await blockLeaks(context, new URL(baseURL ?? '').origin);
    const file = sampleFile('secret.bin', 3_000, 0x44444444);
    net.watch(file.buffer);
    await page.goto('/tools/leaky-tool');
    await page.locator('input[type="file"]').setInputFiles(file);
    await expect(page.getByTestId('leak-status')).toHaveText('ready');
    await waitUntilQuiet(page);
    net.assertClean();
  });
});
