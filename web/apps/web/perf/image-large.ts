// Large-picture measurement of the image editor (issue #19, T-14): a picture of about 20 megapixels is
// resized, rotated and cropped in a real Chromium against the built app, while the page is watched for
// frames that take long (the work must run in the worker, not on the page). Prints one JSON object;
// nothing is asserted here (the e2e suite holds the regression test), the numbers go into the pull request.
//
//   pnpm e2e:build && node perf/image-large.ts [--width 5472] [--height 3648]

import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { chromium, type Page } from '@playwright/test';
import { preview } from 'vite';

const PORT = 4199;
const APP_ROOT = resolve(import.meta.dirname, '..');

function argument(name: string, fallback: number): number {
  const at = process.argv.indexOf(`--${name}`);
  const value = at === -1 ? undefined : Number(process.argv[at + 1]);
  return value !== undefined && Number.isFinite(value) && value > 0 ? value : fallback;
}

/** A picture with smooth colour and some noise (like a photograph: it does not compress to nothing), made by the browser as a PNG. */
async function picture(page: Page, width: number, height: number): Promise<Buffer> {
  const base64 = await page.evaluate(
    async ({ width, height }) => {
      const canvas = new OffscreenCanvas(width, height);
      const context = canvas.getContext('2d');
      if (context === null) {
        throw new Error('no 2D context');
      }
      const data = context.createImageData(width, height);
      let state = 2463534242;
      for (let y = 0; y < height; y += 1) {
        for (let x = 0; x < width; x += 1) {
          state ^= state << 13;
          state ^= state >>> 17;
          state ^= state << 5;
          const noise = (state >>> 0) % 24;
          const at = (y * width + x) * 4;
          data.data[at] = ((x * 255) / width + noise) % 256;
          data.data[at + 1] = ((y * 255) / height + noise) % 256;
          data.data[at + 2] = (((x + y) * 255) / (width + height) + noise) % 256;
          data.data[at + 3] = 255;
        }
      }
      context.putImageData(data, 0, 0);
      const blob = await canvas.convertToBlob({ type: 'image/png' });
      const bytes = new Uint8Array(await blob.arrayBuffer());
      let text = '';
      for (let at = 0; at < bytes.length; at += 0x8000) {
        text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
      }
      return btoa(text);
    },
    { width, height },
  );
  return Buffer.from(base64, 'base64');
}

interface Watch {
  readonly worstFrameMs: number;
  readonly frames: number;
  readonly longTasks: number;
  readonly longestTaskMs: number;
  readonly blockedMs: number;
}

/** Starts counting frames and long tasks on the page; the returned function stops and reports. */
async function watch(page: Page): Promise<() => Promise<Watch>> {
  await page.evaluate(() => {
    const state = {
      last: performance.now(),
      worst: 0,
      frames: 0,
      tasks: [] as number[],
      stopped: false,
    };
    const tick = (): void => {
      if (state.stopped) {
        return;
      }
      const now = performance.now();
      state.worst = Math.max(state.worst, now - state.last);
      state.last = now;
      state.frames += 1;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        state.tasks.push(entry.duration);
      }
    }).observe({ type: 'longtask', buffered: true });
    (window as unknown as { __watch: typeof state }).__watch = state;
  });
  return async () =>
    page.evaluate(() => {
      const state = (
        window as unknown as {
          __watch: { worst: number; frames: number; tasks: number[]; stopped: boolean };
        }
      ).__watch;
      state.stopped = true;
      return {
        worstFrameMs: Math.round(state.worst),
        frames: state.frames,
        longTasks: state.tasks.length,
        longestTaskMs: Math.round(Math.max(0, ...state.tasks)),
        blockedMs: Math.round(state.tasks.reduce((sum, task) => sum + task, 0)),
      };
    });
}

/** Opens the tool with `file` and returns once the picture is read (header and preview). */
async function load(page: Page, path: string): Promise<number> {
  await page.goto(`http://127.0.0.1:${String(PORT)}/tools/image-edit`);
  const started = performance.now();
  await page.locator('input[type="file"]').setInputFiles(path);
  await page.getByRole('img', { name: /^Preview of/ }).waitFor({ timeout: 120_000 });
  return Math.round(performance.now() - started);
}

/** Applies the changes and returns the milliseconds until the download is offered, with what the page did meanwhile. */
async function apply(page: Page): Promise<{ readonly ms: number } & Watch> {
  const stop = await watch(page);
  const started = performance.now();
  await page.getByRole('button', { name: 'Apply changes', exact: true }).click();
  await page
    .getByRole('link', { name: /^Download .*_edited\./ })
    .first()
    .waitFor({ timeout: 300_000 });
  const ms = Math.round(performance.now() - started);
  return { ms, ...(await stop()) };
}

async function main(): Promise<void> {
  const width = argument('width', 5472);
  const height = argument('height', 3648);
  const folder = mkdtempSync(join(tmpdir(), 'stuffcloud-image-perf-'));
  const server = await preview({
    root: APP_ROOT,
    configFile: resolve(APP_ROOT, 'e2e/vite.config.ts'),
    preview: { host: '127.0.0.1', port: PORT, strictPort: true },
  });
  const browser = await chromium.launch();
  try {
    const made = await browser.newPage();
    await made.goto(`http://127.0.0.1:${String(PORT)}/`);
    const generateStart = performance.now();
    const bytes = await picture(made, width, height);
    const generateMs = Math.round(performance.now() - generateStart);
    await made.close();
    const path = join(folder, 'big.png');
    writeFileSync(path, bytes);

    const result: Record<string, unknown> = {
      megapixels: Math.round(((width * height) / 1_000_000) * 10) / 10,
      size: `${String(width)} x ${String(height)}`,
      fileMegabytes: Math.round((bytes.length / 1024 / 1024) * 10) / 10,
      generateMs,
      chromium: browser.version(),
    };

    // Resize to half the width, the proportions kept: the common case ("make it smaller").
    {
      const page = await browser.newPage();
      result['readMs'] = await load(page, path);
      await page.getByLabel('Resize', { exact: true }).selectOption('pixels');
      await page.getByLabel('Width (px)', { exact: true }).fill(String(Math.round(width / 2)));
      await page.keyboard.press('Enter');
      result['resizeHalf'] = await apply(page);
      await page.close();
    }

    // Resize to 4000 px wide as JPEG with quality 85.
    {
      const page = await browser.newPage();
      await load(page, path);
      await page.getByLabel('Resize', { exact: true }).selectOption('pixels');
      await page.getByLabel('Width (px)', { exact: true }).fill('4000');
      await page.keyboard.press('Enter');
      await page.getByLabel('Save as', { exact: true }).selectOption('jpeg');
      result['resize4000Jpeg'] = await apply(page);
      await page.close();
    }

    // Turn a quarter and crop to 16:9 without resizing (the transform pass alone).
    {
      const page = await browser.newPage();
      await load(page, path);
      await page.getByRole('button', { name: 'Rotate right', exact: true }).click();
      await page.getByLabel('Crop to', { exact: true }).selectOption('16:9');
      result['rotateCrop'] = await apply(page);
      await page.close();
    }

    // Enlarge by 150 % (Catmull-Rom, the heavier kernel): 45 MP out, within the 50 MP limit.
    {
      const page = await browser.newPage();
      await load(page, path);
      await page.getByLabel('Resize', { exact: true }).selectOption('percent');
      await page.getByLabel('Percent', { exact: true }).fill('150');
      await page.keyboard.press('Enter');
      result['enlarge150'] = await apply(page);
      await page.close();
    }

    process.stdout.write(`${JSON.stringify(result, undefined, 2)}\n`);
  } finally {
    await browser.close();
    await server.close();
    rmSync(folder, { recursive: true, force: true });
  }
}

await main();
