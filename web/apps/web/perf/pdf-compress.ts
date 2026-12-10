// The measurement behind ADR 0022 (issue #18, T-13): ways to make a PDF smaller, on a fixed test
// set that the script makes itself (tests/pdf-compress-fixtures.ts: scanned pages, text only, mixed),
// compared by size, quality, time, memory and download size. Prints one JSON object; nothing is
// asserted here (the unit and end-to-end tests hold the regression), the numbers go into the ADR.
//
//   (a) the tool: the compressor of src/tools/pdf-compress in a real Chromium against the built app,
//       three presets (low, medium, high); time from the click to the result, memory as the peak
//       working set of the browser's processes, quality as the PSNR of the rendered pages
//   (b) structure only: pdf-lib with object streams, and qpdf (WebAssembly, as ADR 0018 ships it)
//       with object streams and recompressed Flate data, in Node
//   (c) Ghostscript as WebAssembly, only when `--gs <folder>` names an unpacked
//       `@jspawn/ghostscript-wasm` (AGPL-3.0, not a dependency of this repository: `npm pack` it into
//       a folder of its own), in a child process of Node with `-dPDFSETTINGS` printer, ebook, screen
//
//   pnpm e2e:build && node perf/pdf-compress.ts [--repeat 3] [--gs <folder>] [--only scan,text,mixed]

import { spawn, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { gzipSync } from 'node:zlib';
import createModule from '@neslinesli93/qpdf-wasm';
import type * as PdfJs from 'pdfjs-dist';
import { chromium, type BrowserContext, type Page } from '@playwright/test';
import { ParseSpeeds, PDFDocument } from 'pdf-lib';
import { preview } from 'vite';
import { removeUnreachable } from '../src/pdf/graph.ts';
import { compressPdf } from '../src/tools/pdf-compress/compress.ts';
import { PRESET_IDS, PRESETS } from '../src/tools/pdf-compress/presets.ts';
import { nodeCodec } from '../tests/pdf-compress-codec.ts';
import {
  makeMixedPdf,
  makeScanPdf,
  makeTextPdf,
  SCAN_HEAVY,
} from '../tests/pdf-compress-fixtures.ts';

const PORT = 4197;
const APP_ROOT = resolve(import.meta.dirname, '..');
const require = createRequire(import.meta.url);
const KIB = 1024;

function option(name: string): string | undefined {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? undefined : process.argv[at + 1];
}

interface Sample {
  readonly name: string;
  readonly bytes: Uint8Array<ArrayBuffer>;
}

async function testSet(): Promise<Sample[]> {
  const text = await makeTextPdf(40);
  const all: Sample[] = [
    { name: 'scan', bytes: await makeScanPdf(SCAN_HEAVY) },
    { name: 'text', bytes: text },
    // The same text file after qpdf packed its objects: what a file from a word processor or a
    // browser looks like, and what a second pass can still win.
    {
      name: 'text-packed',
      bytes: new Uint8Array((await qpdfStructure({ name: 'text', bytes: text })).bytes),
    },
    { name: 'mixed', bytes: await makeMixedPdf() },
  ];
  if (process.argv.includes('--large')) {
    // Six A4 pages at 300 dpi (8.7 megapixels each): where the memory of a job shows.
    all.push({
      name: 'large',
      bytes: await makeScanPdf({
        pages: 6,
        width: 2480,
        height: 3508,
        dpi: 300,
        quality: 90,
        seed: 9,
      }),
    });
  }
  const only = option('only')?.split(',');
  return only === undefined ? all : all.filter((sample) => only.includes(sample.name));
}

function median(values: readonly number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
}

function round(value: number, digits = 1): number {
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

/** The share the output saves, in percent of the input. */
function saved(before: number, after: number): number {
  return round(100 - (100 * after) / before);
}

/** The sum of the peak working sets (KiB) of every process whose command line holds `marker`. */
function peakMemoryKib(marker: string): number {
  if (process.platform === 'win32') {
    const script =
      `Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*${marker}*' } | ` +
      'Measure-Object -Property PeakWorkingSetSize -Sum | ForEach-Object { $_.Sum }';
    const result = spawnSync('powershell', ['-NoProfile', '-Command', script], {
      encoding: 'utf8',
    });
    return Number(result.stdout.trim()) || 0;
  }
  const pids = spawnSync('pgrep', ['-f', marker], { encoding: 'utf8' }).stdout.split('\n');
  let total = 0;
  for (const pid of pids.filter((entry) => entry !== '')) {
    try {
      const status = readFileSync(`/proc/${pid}/status`, 'utf8');
      total += Number(/VmHWM:\s+(\d+)/.exec(status)?.[1] ?? 0);
    } catch {
      // The process ended between the two calls.
    }
  }
  return total;
}

// ---- quality: the pages drawn by pdf.js in the page, compared as PSNR ----------------------------

const PDFJS_DIR = resolve(require.resolve('pdfjs-dist/package.json'), '..', 'build');

async function openRenderer(context: BrowserContext): Promise<Page> {
  const page = await context.newPage();
  await page.route('http://spike.test/**', async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/blank') {
      await route.fulfill({
        contentType: 'text/html',
        body: '<!doctype html><title>spike</title>',
      });
    } else {
      await route.fulfill({
        contentType: 'text/javascript',
        body: readFileSync(join(PDFJS_DIR, path.replace('/pdfjs/', ''))),
      });
    }
  });
  await page.goto('http://spike.test/blank');
  return page;
}

interface Quality {
  /** Mean of the pages that differ at all. */
  readonly meanDb: number;
  readonly minDb: number;
  /** Pages that came out exactly the same. */
  readonly identicalPages: number;
}

/** PSNR of every page of `after` drawn at `dpi` against the same page of `before`, in dB (`Infinity` as 999). */
async function pageQuality(
  page: Page,
  before: Uint8Array,
  after: Uint8Array,
  dpi = 100,
): Promise<Quality> {
  const result = await page.evaluate(
    async ({ first, second, dpi: resolution }) => {
      // The address is in a variable so that TypeScript does not look for a module of that name.
      const module = 'http://spike.test/pdfjs/pdf.mjs';
      const pdfjs = (await import(module)) as typeof PdfJs;
      pdfjs.GlobalWorkerOptions.workerSrc = 'http://spike.test/pdfjs/pdf.worker.mjs';
      const bytes = (text: string): Uint8Array =>
        Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
      const draw = async (text: string): Promise<ImageData[]> => {
        const task = pdfjs.getDocument({ data: bytes(text) });
        const document = await task.promise;
        const pictures: ImageData[] = [];
        for (let number = 1; number <= document.numPages; number += 1) {
          const sheet = await document.getPage(number);
          const viewport = sheet.getViewport({ scale: resolution / 72 });
          const canvas = new OffscreenCanvas(Math.ceil(viewport.width), Math.ceil(viewport.height));
          const context = canvas.getContext('2d', { willReadFrequently: true });
          if (context === null) {
            throw new Error('no 2D context');
          }
          context.fillStyle = 'white';
          context.fillRect(0, 0, canvas.width, canvas.height);
          await sheet.render({
            canvasContext: context as unknown as CanvasRenderingContext2D,
            canvas: canvas as unknown as HTMLCanvasElement,
            viewport,
          }).promise;
          pictures.push(context.getImageData(0, 0, canvas.width, canvas.height));
        }
        await task.destroy();
        return pictures;
      };
      const a = await draw(first);
      const b = await draw(second);
      const values: number[] = [];
      for (const [index, left] of a.entries()) {
        const right = b[index];
        if (right?.width !== left.width || right.height !== left.height) {
          values.push(-1);
          continue;
        }
        let squares = 0;
        for (let at = 0; at < left.data.length; at += 4) {
          for (let channel = 0; channel < 3; channel += 1) {
            const difference = (left.data[at + channel] ?? 0) - (right.data[at + channel] ?? 0);
            squares += difference * difference;
          }
        }
        const mean = squares / (left.width * left.height * 3);
        values.push(mean === 0 ? 999 : 10 * Math.log10((255 * 255) / mean));
      }
      return values;
    },
    {
      first: Buffer.from(before).toString('base64'),
      second: Buffer.from(after).toString('base64'),
      dpi,
    },
  );
  const differing = result.filter((value) => value < 999);
  return {
    meanDb:
      differing.length === 0
        ? 999
        : round(differing.reduce((sum, value) => sum + value, 0) / differing.length),
    minDb: round(Math.min(...result)),
    identicalPages: result.length - differing.length,
  };
}

// ---- (a) the tool in Chromium ----------------------------------------------------------------------

interface ToolRun {
  readonly ms: number;
  readonly peakMemoryMiB: number;
  readonly baselineMemoryMiB: number;
  readonly bytes: Uint8Array;
  readonly status: string;
}

async function runTool(folder: string, sample: Sample, preset: string): Promise<ToolRun> {
  const marker = mkdtempSync(join(folder, 'profile-'));
  const context = await chromium.launchPersistentContext(marker, { locale: 'en-US' });
  try {
    const page = await context.newPage();
    await page.goto(`http://127.0.0.1:${String(PORT)}/tools/pdf-compress`);
    const path = join(folder, `${sample.name}.pdf`);
    writeFileSync(path, sample.bytes);
    await page.locator('input[type="file"]').setInputFiles(path);
    await page
      .getByText(/opened: \d+ pages?\./)
      .first()
      .waitFor({ timeout: 120_000 });
    await page
      .getByText(
        preset === 'low'
          ? 'Low compression'
          : preset === 'high'
            ? 'High compression'
            : 'Medium compression',
        { exact: true },
      )
      .click();
    const baseline = peakMemoryKib(marker);
    const started = performance.now();
    await page.getByRole('button', { name: 'Compress', exact: true }).click();
    const status = page.locator('.live [role="status"]');
    await status
      .filter({ hasText: /^(Compressed:|.* is already about as small)/ })
      .waitFor({ timeout: 600_000 });
    const ms = Math.round(performance.now() - started);
    const peak = peakMemoryKib(marker);
    const text = await status.innerText();
    let bytes = sample.bytes;
    const link = page.getByRole('link', { name: /^Download / });
    if ((await link.count()) > 0) {
      const download = page.waitForEvent('download');
      await link.click();
      bytes = new Uint8Array(readFileSync(await (await download).path()));
    }
    return {
      ms,
      peakMemoryMiB: round(peak / KIB, 0),
      baselineMemoryMiB: round(baseline / KIB, 0),
      bytes,
      status: text,
    };
  } finally {
    await context.close();
    rmSync(marker, { recursive: true, force: true });
  }
}

// ---- (b) structure ------------------------------------------------------------------------------

async function pdfLibStructure(sample: Sample): Promise<{ ms: number; bytes: Uint8Array }> {
  const started = performance.now();
  const document = await PDFDocument.load(sample.bytes, {
    parseSpeed: ParseSpeeds.Fastest,
    updateMetadata: false,
  });
  removeUnreachable(document.context);
  const bytes = await document.save({
    useObjectStreams: true,
    addDefaultPage: false,
    objectsPerTick: Number.POSITIVE_INFINITY,
  });
  return { ms: Math.round(performance.now() - started), bytes };
}

const QPDF_WASM = require.resolve('@neslinesli93/qpdf-wasm/dist/qpdf.wasm');

/** The Emscripten module of qpdf as far as the measurement uses it (ADR 0018 wraps the same calls). */
interface RawQpdf {
  readonly callMain: (args: string[]) => number;
  readonly FS: {
    readonly writeFile: (path: string, data: Uint8Array) => void;
    readonly readFile: (path: string) => Uint8Array;
    readonly init: (
      input: null,
      output: (byte: number | null) => void,
      error: (byte: number | null) => void,
    ) => void;
  };
}

async function qpdfStructure(sample: Sample): Promise<{ ms: number; bytes: Uint8Array }> {
  const factory = createModule as unknown as (options: {
    readonly locateFile: () => string;
    readonly noInitialRun: boolean;
    readonly preRun: readonly ((module: RawQpdf) => void)[];
  }) => Promise<RawQpdf>;
  const started = performance.now();
  const errors: number[] = [];
  const qpdf = await factory({
    locateFile: () => QPDF_WASM,
    noInitialRun: true,
    preRun: [
      (module) => {
        module.FS.init(
          null,
          () => undefined,
          (byte) => {
            if (byte !== null) {
              errors.push(byte & 0xff);
            }
          },
        );
      },
    ],
  });
  qpdf.FS.writeFile('/in.pdf', sample.bytes);
  const status = qpdf.callMain([
    '/in.pdf',
    '/out.pdf',
    '--object-streams=generate',
    '--recompress-flate',
    '--compression-level=9',
    '--remove-unreferenced-resources=yes',
  ]);
  if (status !== 0 && status !== 3) {
    throw new Error(`qpdf failed: ${new TextDecoder().decode(Uint8Array.from(errors))}`);
  }
  return { ms: Math.round(performance.now() - started), bytes: qpdf.FS.readFile('/out.pdf') };
}

// ---- (c) Ghostscript -----------------------------------------------------------------------------

const GS_RUNNER = `
const fs = require('fs');
const [folder, input, output, setting] = process.argv.slice(2);
const factory = require(folder + '/gs.js');
(async () => {
  const started = performance.now();
  const module = await factory({
    print: () => undefined,
    printErr: () => undefined,
    instantiateWasm: (imports, done) => {
      WebAssembly.instantiate(fs.readFileSync(folder + '/gs.wasm'), imports).then((r) => done(r.instance, r.module));
      return {};
    },
  });
  module.FS.writeFile('input.pdf', fs.readFileSync(input));
  const status = module.callMain(['-sDEVICE=pdfwrite', '-dCompatibilityLevel=1.5', '-dPDFSETTINGS=/' + setting, '-dNOPAUSE', '-dQUIET', '-dBATCH', '-sOutputFile=output.pdf', 'input.pdf']);
  fs.writeFileSync(output, module.FS.readFile('output.pdf'));
  console.log(JSON.stringify({ status, ms: Math.round(performance.now() - started), maxRssKib: process.resourceUsage().maxRSS }));
})();
`;

async function ghostscript(
  folder: string,
  gs: string,
  sample: Sample,
  setting: string,
): Promise<{ ms: number; maxRssMiB: number; bytes: Uint8Array }> {
  const input = join(folder, `${sample.name}.pdf`);
  const output = join(folder, `${sample.name}-gs-${setting}.pdf`);
  writeFileSync(input, sample.bytes);
  const runner = join(folder, 'gs-runner.cjs');
  writeFileSync(runner, GS_RUNNER);
  const answer = await new Promise<string>((done, fail) => {
    const child = spawn(process.execPath, [runner, resolve(gs), input, output, setting], {
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    let out = '';
    child.stdout.on('data', (chunk: Buffer) => {
      out += chunk.toString();
    });
    child.on('error', fail);
    child.on('close', () => {
      done(out);
    });
  });
  const parsed = JSON.parse(answer) as { ms: number; maxRssKib: number };
  return {
    ms: parsed.ms,
    maxRssMiB: round(parsed.maxRssKib / KIB, 0),
    bytes: new Uint8Array(readFileSync(output)),
  };
}

// ---- the report ------------------------------------------------------------------------------------

async function main(): Promise<void> {
  const repeat = Number(option('repeat') ?? 3);
  const gs = option('gs');
  const folder = mkdtempSync(join(tmpdir(), 'stuffcloud-compress-'));
  mkdirSync(folder, { recursive: true });
  const set = await testSet();
  const server = await preview({
    root: APP_ROOT,
    configFile: resolve(APP_ROOT, 'e2e/vite.config.ts'),
    preview: { host: '127.0.0.1', port: PORT, strictPort: true },
  });
  const browser = await chromium.launch();
  const renderer = await openRenderer(await browser.newContext());
  const report: Record<string, unknown> = {
    chromium: browser.version(),
    node: process.version,
    platform: `${process.platform} ${process.arch}`,
    downloads: {
      qpdfWasmGzipKiB: round(gzipSync(readFileSync(QPDF_WASM), { level: 9 }).length / KIB),
      ghostscriptWasmGzipKiB:
        gs === undefined
          ? 'not measured'
          : round(gzipSync(readFileSync(join(gs, 'gs.wasm')), { level: 9 }).length / KIB),
    },
    files: {},
  };
  try {
    for (const sample of set) {
      const entry: Record<string, unknown> = { inputBytes: sample.bytes.length };
      (report['files'] as Record<string, unknown>)[sample.name] = entry;

      const lib = await pdfLibStructure(sample);
      entry['pdfLibObjectStreams'] = {
        bytes: lib.bytes.length,
        savedPercent: saved(sample.bytes.length, lib.bytes.length),
        ms: lib.ms,
        quality: await pageQuality(renderer, sample.bytes, lib.bytes),
      };
      const qpdf = await qpdfStructure(sample);
      entry['qpdfStructure'] = {
        bytes: qpdf.bytes.length,
        savedPercent: saved(sample.bytes.length, qpdf.bytes.length),
        ms: qpdf.ms,
        quality: await pageQuality(renderer, sample.bytes, qpdf.bytes),
      };

      // The same pixel work with a JPEG codec written in JavaScript (the one of the unit tests), and
      // with the quality at 100 and no guard: what only shrinking the pictures does to the pages.
      for (const preset of PRESET_IDS) {
        const wanted = PRESETS[preset];
        const engine = await compressPdf(
          new Blob([sample.bytes]),
          preset,
          { codec: nodeCodec },
          () => undefined,
        );
        const resampled = await compressPdf(
          new Blob([sample.bytes]),
          { dpi: wanted.dpi, quality: 100, minPsnr: 0, maxShare: Number.POSITIVE_INFINITY },
          { codec: nodeCodec },
          () => undefined,
        );
        if (engine.ok && resampled.ok) {
          entry[`engine.${preset}`] = {
            bytes: engine.bytes.length,
            savedPercent: saved(sample.bytes.length, engine.bytes.length),
            worstPictureDb: round(engine.report.worstPsnr),
            quality: await pageQuality(renderer, sample.bytes, engine.bytes),
          };
          entry[`resampleOnly.${String(wanted.dpi)}dpi`] = {
            bytes: resampled.bytes.length,
            quality: await pageQuality(renderer, sample.bytes, resampled.bytes),
          };
        }
      }

      for (const preset of PRESET_IDS) {
        const runs: ToolRun[] = [];
        for (let turn = 0; turn < repeat; turn += 1) {
          runs.push(await runTool(folder, sample, preset));
        }
        const first = runs[0];
        if (first === undefined) {
          continue;
        }
        entry[`tool.${preset}`] = {
          bytes: first.bytes.length,
          savedPercent: saved(sample.bytes.length, first.bytes.length),
          msMedian: median(runs.map((run) => run.ms)),
          peakMemoryMiB: Math.max(...runs.map((run) => run.peakMemoryMiB)),
          baselineMemoryMiB: Math.max(...runs.map((run) => run.baselineMemoryMiB)),
          quality: await pageQuality(renderer, sample.bytes, first.bytes),
          status: first.status,
        };
      }

      if (gs !== undefined) {
        for (const setting of ['printer', 'ebook', 'screen']) {
          const run = await ghostscript(folder, gs, sample, setting);
          entry[`ghostscript.${setting}`] = {
            bytes: run.bytes.length,
            savedPercent: saved(sample.bytes.length, run.bytes.length),
            ms: run.ms,
            maxRssMiB: run.maxRssMiB,
            quality: await pageQuality(renderer, sample.bytes, run.bytes),
          };
        }
      }
    }
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  } finally {
    await browser.close();
    await server.close();
    rmSync(folder, { recursive: true, force: true });
  }
}

await main();
