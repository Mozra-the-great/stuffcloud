import { resolve } from 'node:path';
import { defineConfig, devices } from '@playwright/test';
import { APP_ROOT } from '../paths.ts';

// The hosted sites in real browsers, against the real Caddy (docs/security/hosting.md, ADR 0049). It needs a Caddy
// (`STUFFCLOUD_CADDY` or `STUFFCLOUD_CADDY_IMAGE`) and Python, not the build of the app: a suite of its own (README.md).
export default defineConfig({
  testDir: import.meta.dirname,
  outputDir: resolve(APP_ROOT, 'test-results/serving'),
  fullyParallel: true,
  workers: 2,
  forbidOnly: process.env['CI'] !== undefined,
  retries: 0,
  reporter: [['list']],
  expect: { timeout: 10_000 },
  use: {
    // The certificates are made up for the run (tests/serving/browser_stack.py).
    ignoreHTTPSErrors: true,
    locale: 'en-US',
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: {
        ...devices['Desktop Chrome'],
        // `ignoreHTTPSErrors` does not reach the script of a service worker. Without this none could be
        // installed for want of a certificate, and the test of the refusal would prove nothing.
        launchOptions: { args: ['--ignore-certificate-errors'] },
      },
    },
    { name: 'firefox', use: { ...devices['Desktop Firefox'] } },
  ],
});
