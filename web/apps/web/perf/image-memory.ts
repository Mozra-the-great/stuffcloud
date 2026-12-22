// Memory peak of the image editor with 50-megapixel pictures (issue #279, ADR 0019): a batch of one picture and
// a batch of two. How many of the two run at once is up to the gate (`PIXELS_AT_ONCE` in
// `src/tools/image-edit/gate.ts`; build with `Number.POSITIVE_INFINITY` there to measure it without the limit).
// A real Chromium opens the built app, the pictures are added, "Apply changes" is clicked, and the memory of
// every browser process (page, workers, GPU, network, browser: resident set, summed) is sampled until the
// results are offered. Prints one JSON object; nothing is asserted here, the numbers go into
// docs/PERFORMANCE.md.
//
//   pnpm e2e:build && node perf/image-memory.ts [--width 7071] [--height 7071] [--format png|jpeg|webp] [--repeats 3]
//
// The resident set is read from the operating system (Linux: /proc, macOS: ps, Windows: tasklist) every
// 100 ms or as fast as the system answers; the peak is the highest sum seen, so it can miss a spike
// shorter than that, and it counts what the browser's other processes hold too (the baseline, taken
// when the pictures are loaded and before the edit starts, is subtracted to give the edit's share).
// The size of the pictures is the limit of the tool (7071 x 7071 = 50.0 MP, ADR 0019).

import { execFile } from 'node:child_process';
import { readFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { promisify } from 'node:util';
import { chromium, type Browser, type Page } from '@playwright/test';
import { preview } from 'vite';

const run = promisify(execFile);
const PORT = 4198;
const APP_ROOT = resolve(import.meta.dirname, '..');
const MIB = 1024 * 1024;
/** Reads of the memory that may run at the same time. */
const READERS = 6;

function argument(name: string, fallback: number): number {
  const at = process.argv.indexOf(`--${name}`);
  const value = at === -1 ? undefined : Number(process.argv[at + 1]);
  return value !== undefined && Number.isFinite(value) && value > 0 ? value : fallback;
}

function textArgument(name: string, allowed: readonly string[], fallback: string): string {
  const at = process.argv.indexOf(`--${name}`);
  const value = at === -1 ? undefined : process.argv[at + 1];
  return value !== undefined && allowed.includes(value) ? value : fallback;
}

/** A photograph-like picture (smooth colour and noise, so it does not compress to nothing), made by the browser as a JPEG. */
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
      const blob = await canvas.convertToBlob({ type: 'image/jpeg', quality: 0.85 });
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

/** Resident memory in bytes of each of the processes, by the operating system's own tools. */
async function resident(pids: readonly number[]): Promise<number> {
  if (process.platform === 'linux') {
    return pids.reduce((sum, pid) => {
      try {
        const line = /^VmRSS:\s+(\d+) kB$/m.exec(
          readFileSync(`/proc/${String(pid)}/status`, 'utf8'),
        );
        return sum + (line === null ? 0 : Number(line[1]) * 1024);
      } catch {
        return sum; // the process is gone
      }
    }, 0);
  }
  if (process.platform === 'darwin') {
    const { stdout } = await run('ps', ['-o', 'rss=', '-p', pids.join(',')]).catch(() => ({
      stdout: '',
    }));
    return stdout.split('\n').reduce((sum, line) => sum + (Number(line.trim()) || 0) * 1024, 0);
  }
  if (process.platform === 'win32') {
    // "Image name","PID","Session name","Session#","Mem usage" (a number with the unit and a locale's separators).
    const { stdout } = await run('tasklist', ['/FO', 'CSV', '/NH']).catch(() => ({ stdout: '' }));
    const wanted = new Set(pids);
    return stdout.split(/\r?\n/).reduce((sum, line) => {
      const cells = line.split('","').map((cell) => cell.replaceAll('"', ''));
      const pid = Number(cells[1]);
      const memory = Number((cells[4] ?? '').replace(/\D/g, ''));
      return wanted.has(pid) ? sum + memory * 1024 : sum;
    }, 0);
  }
  throw new Error(`the resident memory is not read on ${process.platform}`);
}

/** The process ids of the browser: the browser itself, every renderer, the GPU process and the utility processes. */
async function browserPids(browser: Browser): Promise<number[]> {
  const session = await browser.newBrowserCDPSession();
  const { processInfo } = await session.send('SystemInfo.getProcessInfo');
  await session.detach();
  return processInfo.map((info) => info.id);
}

interface Peak {
  readonly baselineMiB: number;
  readonly peakMiB: number;
  readonly editMiB: number;
  readonly samples: number;
  readonly seconds: number;
}

/** One run in a fresh browser: the pictures are added, the edit is started, the memory is watched until the results are offered. */
async function scenario(paths: readonly string[], format: string): Promise<Peak> {
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${String(PORT)}/tools/image-edit`);
    await page.locator('input[type="file"]').setInputFiles([...paths]);
    await page.getByRole('img', { name: /^Preview of/ }).waitFor({ timeout: 300_000 });
    await page.getByText('Reading file…').waitFor({ state: 'detached', timeout: 300_000 });
    await page.getByRole('button', { name: 'Rotate right', exact: true }).click();
    await page.getByLabel('Save as', { exact: true }).selectOption(format);
    // Let the preview and the header jobs finish and the allocator settle before the baseline.
    await page.waitForTimeout(3000);
    const pids = await browserPids(browser);
    const baseline = await resident(pids);
    let peak = baseline;
    let samples = 0;
    // An object, not a variable: the loop below reads it while the code after the click sets it.
    const watch = { on: true };
    let inFlight = 0;
    // Reading the memory of other processes takes a while on some systems (Windows: `tasklist` is a process of
    // its own, about half a second): a new read starts every 100 ms without waiting for the last one, up to
    // `READERS` at a time, so the samples lie closer together than one read takes.
    const sampler = (async () => {
      while (watch.on) {
        if (inFlight < READERS) {
          inFlight += 1;
          // The workers start with the click, so the list of processes is read again with every sample.
          void browserPids(browser)
            .catch(() => pids)
            .then(resident)
            .then((now) => {
              peak = Math.max(peak, now);
              samples += 1;
            })
            .finally(() => {
              inFlight -= 1;
            });
        }
        await new Promise((done) => setTimeout(done, 100));
      }
    })();
    const started = performance.now();
    await page.getByRole('button', { name: 'Apply changes', exact: true }).click();
    await page
      .getByRole('link', { name: /^Download .*_edited\./ })
      .first()
      .waitFor({ timeout: 900_000 });
    const seconds = (performance.now() - started) / 1000;
    watch.on = false;
    await sampler;
    // The reads that are still running are not waited for: the last half second of a finished edit has no peak.
    return {
      baselineMiB: Math.round(baseline / MIB),
      peakMiB: Math.round(peak / MIB),
      editMiB: Math.round((peak - baseline) / MIB),
      samples,
      seconds: Math.round(seconds * 10) / 10,
    };
  } finally {
    await browser.close();
  }
}

/** The runs of one scenario, each in a fresh browser; the run with the highest peak is reported (the peaks of all runs are listed). */
async function repeated(
  count: number,
  paths: readonly string[],
  format: string,
): Promise<Peak & { readonly editMiBOfEveryRun: number[]; readonly secondsOfEveryRun: number[] }> {
  const runs: Peak[] = [];
  for (let at = 0; at < count; at += 1) {
    runs.push(await scenario(paths, format));
  }
  const worst = runs.reduce((most, run) => (run.editMiB > most.editMiB ? run : most));
  return {
    ...worst,
    editMiBOfEveryRun: runs.map((run) => run.editMiB),
    secondsOfEveryRun: runs.map((run) => run.seconds),
  };
}

async function main(): Promise<void> {
  const width = argument('width', 7071);
  const height = argument('height', 7071);
  const format = textArgument('format', ['png', 'jpeg', 'webp'], 'png');
  const folder = mkdtempSync(join(tmpdir(), 'stuffcloud-image-memory-'));
  const server = await preview({
    root: APP_ROOT,
    configFile: resolve(APP_ROOT, 'e2e/vite.config.ts'),
    preview: { host: '127.0.0.1', port: PORT, strictPort: true },
  });
  try {
    const maker = await chromium.launch();
    const made = await maker.newPage();
    await made.goto(`http://127.0.0.1:${String(PORT)}/`);
    const bytes = await picture(made, width, height);
    const version = maker.version();
    await maker.close();
    const first = join(folder, 'first.jpg');
    const second = join(folder, 'second.jpg');
    writeFileSync(first, bytes);
    writeFileSync(second, bytes);

    const result: Record<string, unknown> = {
      megapixels: Math.round(((width * height) / 1_000_000) * 10) / 10,
      size: `${String(width)} x ${String(height)}`,
      fileMegabytes: Math.round((bytes.length / MIB) * 10) / 10,
      edit: `Rotate right, saved as ${format}`,
      platform: process.platform,
      chromium: version,
    };
    const repeats = argument('repeats', 3);
    result['oneEdit'] = await repeated(repeats, [first], format);
    result['twoEdits'] = await repeated(repeats, [first, second], format);
    process.stdout.write(`${JSON.stringify(result, undefined, 2)}\n`);
  } finally {
    await server.close();
    rmSync(folder, { recursive: true, force: true });
  }
}

await main();
