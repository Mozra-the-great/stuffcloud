import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { defineConfig, devices } from '@playwright/test';
import { APP_ROOT, E2E_DIST } from './paths.ts';

// The privacy check must see what the offline service worker sends (ADR 0017). Verified in the
// installed Playwright 1.65.1 (its `playwright-core` source): Chromium reports a service worker's own
// requests unless `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set, and 1.65.1 does not read the
// experimental switch below at all. The switch is kept as a no-op there; whether an older release needs
// it is not verified. The variable that turns the reporting off is refused. Firefox did not report a
// worker's requests to Playwright 1.65.1 (e2e/README.md).
if (process.env['PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK'] !== undefined) {
  throw new Error(
    'PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK hides the service worker from the privacy check; unset it',
  );
}
process.env['PW_EXPERIMENTAL_SERVICE_WORKER_NETWORK_EVENTS'] = '1';

// `E2E_PORT` is for a machine that runs the suite of two checkouts at once: a second run on the same port
// would test the build the first one serves (`reuseExistingServer`).
const PORT = Number(process.env['E2E_PORT'] ?? '4173');
if (!Number.isInteger(PORT) || PORT < 1024 || PORT > 65_535) {
  throw new Error('E2E_PORT must be a port number from 1024 to 65535');
}
const BASE_URL = `http://127.0.0.1:${String(PORT)}`;

if (!existsSync(resolve(E2E_DIST, 'index.html'))) {
  throw new Error(
    'the end-to-end build is missing: run `pnpm e2e:build` (or `pnpm e2e` from web/)',
  );
}

// The tests run against the built app (`vite build`, then `vite preview`), never the dev server:
// what is tested is what ships, minified chunks, hashed assets and lazy routes included.
export default defineConfig({
  testDir: resolve(import.meta.dirname, 'specs'),
  outputDir: resolve(APP_ROOT, 'test-results'),
  fullyParallel: true,
  // Few workers: each opens its own browser, and a burst of them is what makes a loopback
  // connection time out on a busy machine, which looks like a broken page.
  workers: process.env['CI'] === undefined ? 4 : 2,
  forbidOnly: process.env['CI'] !== undefined,
  // No retries: a test that passes on the second try is a flaky test, and it stays red.
  retries: 0,
  reporter:
    process.env['CI'] === undefined
      ? [['list']]
      : [
          ['list'],
          ['html', { outputFolder: resolve(APP_ROOT, 'playwright-report'), open: 'never' }],
        ],
  expect: { timeout: 10_000 },
  use: {
    baseURL: BASE_URL,
    // Fixed so that the language, motion and colours do not depend on the machine.
    locale: 'en-US',
    timezoneId: 'UTC',
    colorScheme: 'dark',
    reducedMotion: 'reduce',
    trace: 'retain-on-failure',
  },
  projects: [
    { name: 'chromium', use: { ...devices['Desktop Chrome'] } },
    {
      name: 'firefox',
      use: {
        ...devices['Desktop Firefox'],
        launchOptions: {
          firefoxUserPrefs: {
            // Firefox remembers what a test submits in a form and suggests it when a later test of the
            // worker fills in the same text. A click soon after that reached the page without its
            // `mousedown` in about one of 90 tries, so nothing was pressed; never without the memory (#381).
            // A spec with `launchOptions` of its own replaces these.
            'browser.formfill.enable': false,
          },
        },
      },
    },
  ],
  webServer: {
    command: `pnpm exec vite preview --config e2e/vite.config.ts --host 127.0.0.1 --port ${String(PORT)} --strictPort`,
    cwd: APP_ROOT,
    url: BASE_URL,
    reuseExistingServer: process.env['CI'] === undefined,
    timeout: 60_000,
  },
});
