import type { Page } from '@playwright/test';
import { expect, test } from '../support/fixtures.ts';
import { imageSample } from '../support/images.ts';
import { png } from '../support/png.ts';
import {
  cachedPaths,
  cacheNames,
  serveBuildCopy,
  waitForServiceWorker,
  type BuildCopy,
} from '../support/service-worker.ts';

// The model of the background remover is cached in the browser (T-16, #21, ADR 0024, ADR 0017): the
// offline service worker keeps the model and its runtime after the first cut, so a later cut needs
// no network at all. Like `offline.spec.ts`, this runs against its own copy of the build on its own
// server and stops it; the server's log is the proof of what was fetched, in both browsers.

let copy: BuildCopy | undefined;

test.use({
  // eslint-disable-next-line no-empty-pattern
  baseURL: async ({}, use) => {
    copy = await serveBuildCopy();
    await use(copy.origin);
    await copy.close();
    copy = undefined;
  },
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

const PICTURE = png(64, 48, (x) => (x < 32 ? [220, 30, 30] : [30, 30, 220]));

async function cutOnce(page: Page): Promise<void> {
  await page.goto('/tools/image-background');
  await expect(
    page.getByRole('heading', { level: 1, name: 'Remove image background' }),
  ).toBeVisible();
  await page
    .locator('input[type="file"]')
    .setInputFiles([imageSample('subject.png', 'image/png', PICTURE)]);
  const cut = page.getByRole('button', { name: 'Remove background', exact: true });
  await expect(cut).toBeEnabled();
  await cut.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.live [role="status"]')).toContainText(
    'Done: subject_cutout.png is ready, 64 × 48 px, ',
    { timeout: 90_000 },
  );
}

test.describe('image-background offline', () => {
  test('keeps the model after the first cut and cuts again without a network', async ({
    page,
    net,
  }) => {
    test.setTimeout(150_000);
    net.watch(PICTURE);
    await page.goto('/');
    await waitForServiceWorker(page);
    await cutOnce(page);

    const requests = (pattern: RegExp): number =>
      server()
        .requests()
        .filter((request) => request.method === 'GET' && pattern.test(request.target)).length;
    expect(requests(/\/assets\/u2netp-[^/]*\.onnx$/)).toBe(1);
    expect(requests(/\/assets\/ort-wasm-simd-threaded-[^/]*\.wasm$/)).toBe(1);

    // The service worker kept both files, besides the shell.
    const names = (await cacheNames(page)).filter((name) => name.startsWith('stuffcloud-'));
    expect(names).toHaveLength(1);
    const paths = await cachedPaths(page, names[0] ?? '');
    expect(paths.filter((path) => /\/assets\/u2netp-[^/]*\.onnx$/.test(path))).toHaveLength(1);
    expect(
      paths.filter((path) => /\/assets\/ort-wasm-simd-threaded-[^/]*\.wasm$/.test(path)),
    ).toHaveLength(1);

    // Now the network is gone: a fresh page, a fresh worker, and the model comes from the cache.
    await server().stop();
    await cutOnce(page);
  });
});
