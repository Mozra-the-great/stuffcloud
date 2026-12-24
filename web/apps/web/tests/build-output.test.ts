import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { STICKER_NAMES } from '@stuffcloud/tools';
import { build } from 'vite';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  check,
  formatFailures,
  readBudgets,
  readBuild,
  readToolLimits,
} from '../scripts/perf-budget.ts';
import { appRoot } from './helpers.ts';

let outDir = '';
const files = new Map<string, string>();

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
}

beforeAll(async () => {
  outDir = mkdtempSync(join(tmpdir(), 'stuffcloud-web-build-'));
  await build({
    root: appRoot,
    configFile: resolve(appRoot, 'vite.config.ts'),
    logLevel: 'silent',
    // The manifest maps the chunks to the tools for the performance budgets (below).
    build: { outDir, emptyOutDir: true, manifest: true },
  });
  for (const path of walk(outDir)) {
    files.set(relative(outDir, path).replaceAll('\\', '/'), path);
  }
}, 120_000);

afterAll(() => {
  rmSync(outDir, { recursive: true, force: true });
});

function text(pattern: RegExp): string[] {
  return [...files.entries()]
    .filter(([name]) => pattern.test(name))
    .map(([, path]) => readFileSync(path, 'utf8'));
}

describe('production build output', () => {
  it('emits the app page and the component gallery', () => {
    expect(files.has('index.html')).toBe(true);
    expect(files.has('gallery.html')).toBe(true);
  });

  it('ships kern’s Code theme only, and both pages select it (ADR 0014)', () => {
    for (const page of ['index.html', 'gallery.html']) {
      const html = readFileSync(files.get(page) ?? '', 'utf8');
      expect(html).toMatch(/<html[^>]*data-theme="code"/);
      expect(html).not.toMatch(/<body[^>]*data-theme/);
    }
    const css = text(/\.css$/).join('\n');
    expect(css).toMatch(/\[data-theme\^=['"]?code['"]?\]/);
    expect(css).toContain('--k-bg:#101012');
    // The design has no body line height: kern's Code theme sets `normal` itself (kern#145), so the app
    // carries no override.
    expect(css).not.toContain('body[data-theme]{line-height');
    // On the root the theme follows the reader's default font size (kern#144), not a px size.
    expect(css).toMatch(/font-size:calc\(var\(--k-root-scale\)\s*\*\s*1rem\)/);
    for (const other of ['flower', 'pop', 'line']) {
      expect(css).not.toMatch(new RegExp(`\\[data-theme\\^=['"]?${other}['"]?\\]`));
    }
  });

  it('emits all six font files as separate assets (never inlined)', () => {
    const fonts = [...files.keys()].filter((name) => name.endsWith('.woff2'));
    expect(fonts).toHaveLength(6);
    for (const name of fonts) {
      expect(name.startsWith('assets/')).toBe(true);
    }
  });

  it('references fonts by same-origin path only, and every referenced file exists', () => {
    const css = text(/\.css$/).join('\n');
    const urls = [...css.matchAll(/url\(([^)]+)\)/g)].map((m) => (m[1] ?? '').replace(/['"]/g, ''));
    expect(urls.length).toBeGreaterThanOrEqual(6);
    for (const url of urls) {
      expect(url, 'an asset URL leaves the origin or is inlined').toMatch(/^\/assets\/[\w.-]+$/);
      expect(files.has(url.slice(1)), `${url} is missing from the build`).toBe(true);
    }
  });

  it('emits the nine mascot svgs, the logo, every tool sticker and the season art as files and never inlines them', () => {
    const svgs = [...files.keys()].filter((name) => name.endsWith('.svg'));
    // The season art (kern's `assets/code/seasonal`) is emitted for the lazy season layer (#199).
    const seasonal = readdirSync(
      resolve(appRoot, 'node_modules/@mozra-the-great/kern/assets/code/seasonal'),
    ).filter((name) => name.endsWith('.svg'));
    expect(seasonal.length).toBeGreaterThan(0);
    expect(svgs).toHaveLength(10 + STICKER_NAMES.length + seasonal.length);
    for (const art of seasonal) {
      const stem = art.slice(0, -'.svg'.length);
      expect(
        svgs.some((name) => name.startsWith(`assets/${stem}-`)),
        `season art ${art} is missing from the build`,
      ).toBe(true);
    }
    expect(svgs.filter((name) => name.startsWith('assets/logo-'))).toHaveLength(1);
    for (const sticker of STICKER_NAMES) {
      expect(
        svgs.some((name) => name.startsWith(`assets/sticker-${sticker}-`)),
        `sticker ${sticker} is missing from the build`,
      ).toBe(true);
    }
    for (const name of svgs) {
      expect(name.startsWith('assets/')).toBe(true);
    }
    // The app's own code: the PDF workers carry pdf.js and pdf-lib, libraries with strings of their
    // own (the workers are checked in the next test).
    const scripts = text(
      /^(?!assets\/(?:ops-worker|thumbs-worker|render-worker|images-worker|pdf\.worker\.min)-).*\.js$/,
    ).join('\n');
    expect(scripts).not.toContain('data:image/svg+xml');
    for (const name of svgs) {
      expect(scripts, `${name} is not referenced by the app`).toContain(
        name.slice('assets/'.length),
      );
    }
  });

  it('emits the PDF workers as files of /assets, and the thumbnail worker starts pdf.js from there', () => {
    const names = [...files.keys()];
    const pick = (prefix: string): string[] =>
      names.filter((name) => name.startsWith(`assets/${prefix}-`) && name.endsWith('.js'));
    expect(pick('ops-worker')).toHaveLength(1);
    const [thumbs] = pick('thumbs-worker');
    const [parser] = pick('pdf.worker.min');
    expect(pick('thumbs-worker')).toHaveLength(1);
    expect(pick('pdf.worker.min')).toHaveLength(1);
    // The workers of the two converters: pdf-lib for images to PDF, pdf.js for PDF to images.
    expect(pick('images-worker')).toHaveLength(1);
    const [render] = pick('render-worker');
    expect(pick('render-worker')).toHaveLength(1);
    for (const worker of [thumbs, render]) {
      const source = readFileSync(files.get(worker ?? '') ?? '', 'utf8');
      // The parser worker is a file of the build, found by a path under /assets (no CDN, no URL).
      expect(source).toContain((parser ?? '').slice('assets/'.length));
      expect(source).not.toMatch(
        /https?:\/\/(?!www\.w3\.org|mozilla\.github\.io|github\.com|www\.mozilla\.org|developer\.mozilla\.org|bugzilla\.mozilla\.org)[\w.-]+\.\w+\/[^\s`'"]*\.(?:js|mjs|wasm|ttf|pfb|bcmap)/,
      );
    }
  });

  it('ships the mascot motion as a transform-only, reduced-motion-aware stylesheet', () => {
    const css = text(/\.css$/).join('\n');
    const has = (pattern: RegExp): boolean => pattern.test(css);
    // kern's Mascot reads the period and the offset from theme tokens with the design's values as
    // fallbacks; no theme sets them, so 1.2 s and 4 px are what ships. The minifier writes `100%` as `to`.
    expect(has(/--k-mascot-bob-(?:period|offset)\s*:/), 'no theme overrides the bob').toBe(false);
    expect(
      has(
        /animation:[\w-]*bob var\(--k-mascot-bob-period,1\.2s\) (?:steps\(1\)|step-end) infinite\}/,
      ),
      'two-step idle animation',
    ).toBe(true);
    expect(
      has(
        /@keyframes [\w-]*bob\{0%,49%\{transform:translateY\(0\)\}50%,to\{transform:translateY\(calc\(var\(--k-mascot-bob-offset,4px\) \* -1\)\)\}\}/,
      ),
      'transform-only keyframes',
    ).toBe(true);
    expect(
      has(
        /@media \(prefers-reduced-motion:reduce\)\{\[data-motion\][\w.-]* img[^{]*\{animation:none\}\}/,
      ),
      'reduced motion shows the still pose',
    ).toBe(true);
    expect(has(/image-rendering:pixelated/), 'pixelated scaling').toBe(true);
  });

  // The same check as `pnpm check-budgets` in CI (job `perf`), so a local `pnpm test` shows an
  // exceeded budget too. docs/PERFORMANCE.md has the numbers and the rules.
  it('stays within every performance budget: the shell and each tool, as gzip', async () => {
    const findings = check(readBuild(outDir), readBudgets(), await readToolLimits());
    expect(formatFailures(findings), 'a budget is exceeded').toContain(
      '0 performance budgets exceeded',
    );
    expect(findings.length).toBeGreaterThan(50);
    // Nothing is vacuous: the shell's script is real code, and the PDF tools reach the pdf.js engine.
    const size = (scope: string, metric: string): number =>
      findings.find((finding) => finding.scope === scope && finding.metric === metric)?.gzipBytes ??
      0;
    expect(size('shell', 'script')).toBeGreaterThan(20_000);
    expect(size('tool pdf-split', 'assets')).toBeGreaterThan(200_000);
    expect(size('tool uuid', 'assets')).toBe(0);
  });

  it('emits the offline worker as one classic script at the root, with the shell of this build (ADR 0017)', () => {
    const worker = readFileSync(files.get('sw.js') ?? '', 'utf8');
    expect(worker).not.toMatch(/^\s*(?:import|export)\b/m);
    expect(worker).not.toMatch(/\bimport\s*\(|importScripts|\beval\(|new Function|blob:/);
    expect(worker).not.toContain('__STUFFCLOUD_OFFLINE_MANIFEST__');
    // The manifest is one JSON object somewhere in the script; where it stands is up to the bundler.
    const manifests = worker.match(/\{"buildId":"[^"]*","precache":\[[^\]]*\]\}/g) ?? [];
    expect(manifests).toHaveLength(1);
    const manifest = JSON.parse(manifests[0] ?? '') as {
      buildId: string;
      precache: string[];
    };
    expect(manifest.buildId).toMatch(/^[0-9a-f]{16}$/);
    expect(manifest.precache[0]).toBe('/');
    const index = readFileSync(files.get('index.html') ?? '', 'utf8');
    for (const [, path] of index.matchAll(/(?:src|href)="(\/assets\/[^"]+)"/g)) {
      expect(manifest.precache).toContain(path);
    }
    for (const path of manifest.precache.slice(1)) {
      expect(files.has(path.slice(1)), path).toBe(true);
      expect(path.startsWith('/assets/')).toBe(true);
    }
    // The pages of the shell are in it, no tool is.
    for (const page of ['Home', 'Tools', 'NotFound', 'Privacy', 'Imprint']) {
      expect(manifest.precache.some((path) => path.startsWith(`/assets/${page}-`))).toBe(true);
    }
    expect(manifest.precache.some((path) => path.startsWith('/assets/Tool-'))).toBe(false);
  });

  it('keeps the benchmark out of the build', () => {
    expect([...files.keys()].some((name) => name.includes('bench'))).toBe(false);
  });

  it('has no external or data: reference in css or html', () => {
    for (const content of [...text(/\.css$/), ...text(/\.html$/)]) {
      expect(content).not.toMatch(/(?:src|href)=["']https?:/);
      expect(content).not.toMatch(/url\(\s*["']?(?:https?:)?\/\//);
      expect(content).not.toContain('fonts.googleapis.com');
      expect(content).not.toContain('fonts.gstatic.com');
      expect(content).not.toMatch(/url\(\s*["']?data:/);
      expect(content).not.toContain('@import');
    }
  });

  it('has no font CDN anywhere in the scripts', () => {
    for (const content of text(/\.js$/)) {
      expect(content).not.toContain('fonts.googleapis.com');
      expect(content).not.toContain('fonts.gstatic.com');
    }
  });

  it("keeps kern's Code theme tokens in the shipped stylesheet", () => {
    const css = text(/\.css$/).join('\n');
    expect(css).toContain('--k-bg:#101012');
    expect(css).toContain('--k-font-display:"Silkscreen"');
  });
});
