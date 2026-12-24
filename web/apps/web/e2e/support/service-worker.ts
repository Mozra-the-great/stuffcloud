import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, type Page } from '@playwright/test';
import { serveBuild, type ServedRequest, type ServeOptions } from '../../scripts/static-server.ts';
import { E2E_DIST } from '../paths.ts';

// Helpers for the offline service worker (T-25b, #190, ADR 0017). The app registers `/sw.js` after
// `load` in the production and end-to-end builds; it precaches the shell, then takes control.

/** Waits until the page is controlled by an active service worker. */
export async function waitForServiceWorker(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
  });
  await expect
    .poll(() => page.evaluate(() => navigator.serviceWorker.controller?.state ?? 'none'))
    .toBe('activated');
}

/** The names of the page origin's caches (the worker's are `stuffcloud-<build id>`). */
export function cacheNames(page: Page): Promise<string[]> {
  return page.evaluate(() => caches.keys());
}

/** The paths in a cache, sorted. */
export function cachedPaths(page: Page, name: string): Promise<string[]> {
  return page.evaluate(async (cache) => {
    const keys = await (await caches.open(cache)).keys();
    return keys.map((request) => new URL(request.url).pathname).sort();
  }, name);
}

/** A private copy of the end-to-end build, served the way the Caddyfile serves the app. */
export interface BuildCopy {
  /** `http://localhost:<port>`, the origin of the copy. */
  readonly origin: string;
  /**
   * Every request the server has received so far, in order (also after `stop`): what the browser
   * and its service worker sent, whatever Playwright reported of it.
   */
  readonly requests: () => readonly ServedRequest[];
  /** Replaces a file of the copy, as a new deployment would. */
  readonly replace: (path: string, change: (text: string) => string) => void;
  /** Stops the server: from then on every request to it fails, as without a network. */
  readonly stop: () => Promise<void>;
  /** Stops the server (when it still runs) and removes the copy. */
  readonly close: () => Promise<void>;
}

/**
 * Copies `dist-e2e` to a temporary directory and serves it with `scripts/static-server.ts` (the
 * server of the Lighthouse gate: `/assets/` immutable, everything else `no-cache`). A test that
 * deploys a new build changes its own copy, never the build the other tests share; the browser
 * fetches a worker update by itself, which Playwright's routing does not see, so a real server it is.
 * Stopping the server is a real loss of the network for the page and the worker in both browsers
 * (Firefox's offline emulation does not reach the service worker).
 */
export async function serveBuildCopy(
  options: Pick<ServeOptions, 'withoutPolicy'> = {},
): Promise<BuildCopy> {
  const dir = mkdtempSync(join(tmpdir(), 'stuffcloud-e2e-build-'));
  cpSync(E2E_DIST, dir, { recursive: true, filter: (source) => !source.endsWith('.map') });
  const received: ServedRequest[] = [];
  const server = await serveBuild(dir, {
    ...options,
    onRequest: (request) => {
      received.push(request);
    },
  });
  let running = true;
  const stop = async (): Promise<void> => {
    if (running) {
      running = false;
      await server.close();
    }
  };
  return {
    origin: new URL(server.url).origin,
    requests: () => received,
    replace: (path, change) => {
      const file = join(dir, path);
      writeFileSync(file, change(readFileSync(file, 'utf8')));
    },
    stop,
    close: async () => {
      await stop();
      rmSync(dir, { recursive: true, force: true });
    },
  };
}
