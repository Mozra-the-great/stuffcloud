import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import type { Plugin } from 'vite';
import { SERVICE_WORKER_PATH, SHELL_PAGE, type OfflineManifest } from '../src/sw/policy.ts';

// Emits the offline service worker (T-25b, #190, ADR 0017) as `/sw.js` and writes the manifest of
// the build into it: the build id (it names the cache) and the files of the shell to precache.
// Runs inside the Vite config and in Node (type stripping): plain TypeScript, no aliases.

/** The worker's entry module. */
export const SERVICE_WORKER_ENTRY = resolve(import.meta.dirname, '../src/sw/sw.ts');

/** The identifier in `src/sw/sw.ts` the manifest replaces. */
export const MANIFEST_PLACEHOLDER = '__STUFFCLOUD_OFFLINE_MANIFEST__';

/** The output file of the worker, relative to the build directory. */
export const SERVICE_WORKER_FILE = SERVICE_WORKER_PATH.slice(1);

/** The page whose files are the shell. */
const SHELL_HTML = 'index.html';

/** The directory of the app's own pages (home, tools list, not found): lazy chunks, but the shell. */
export const PAGES_DIR = resolve(import.meta.dirname, '../src/app/pages');

/** The parts of a build output file this plugin reads (a subset of Rollup's `OutputBundle`). */
export type BundleFile =
  | {
      readonly type: 'asset';
      readonly fileName: string;
      readonly source: string | Uint8Array;
    }
  | {
      readonly type: 'chunk';
      readonly fileName: string;
      readonly code: string;
      /** Static imports (file names); absent in a hand-made bundle means none. */
      readonly imports?: readonly string[];
      /** The module a chunk was made for, when it is the chunk of one module. */
      readonly facadeModuleId?: string | null;
      readonly viteMetadata?: {
        readonly importedAssets: ReadonlySet<string>;
        readonly importedCss: ReadonlySet<string>;
      };
    };

const ASSET_REFERENCE = /\b(?:src|href)="(\/assets\/[^"?#]+)"/g;

/**
 * The files `index.html` loads directly: its module script, the `modulepreload` links and the
 * stylesheets, all under `/assets/`, in the order of the page, each once.
 */
export function shellReferences(html: string): string[] {
  return [...new Set([...html.matchAll(ASSET_REFERENCE)].map((match) => match[1] ?? ''))];
}

/** Whether a module id lies in `dir` (any slash style, as Vite ids use `/` on every system). */
export function isInside(id: string, dir: string): boolean {
  const normal = (path: string): string => path.replaceAll('\\', '/');
  return normal(id).startsWith(`${normal(dir)}/`);
}

/**
 * The precache list: the shell page (`/`) first, then, sorted, every file `index.html` loads, the
 * chunks of the app's own pages (`pages`: file names of chunks; the router loads them lazily, but
 * without them the shell has nothing to show), and everything those chunks import statically:
 * chunks, their CSS and their assets (fonts named by the CSS, the logo, the mascots). Tool chunks are
 * not in it: they are cached when a tool is used. Throws when a file is not in the build, so a broken
 * list never ships.
 */
export function precacheList(
  html: string,
  bundle: Readonly<Record<string, BundleFile>>,
  pages: readonly string[] = [],
): string[] {
  const files = new Set<string>();
  const visit = (fileName: string, from: string): void => {
    if (files.has(fileName)) {
      return;
    }
    const file = bundle[fileName];
    if (file === undefined) {
      throw new Error(`${from} loads /${fileName}, which is not in the build`);
    }
    files.add(fileName);
    if (file.type === 'asset') {
      return;
    }
    for (const imported of [
      ...(file.viteMetadata?.importedCss ?? []),
      ...(file.viteMetadata?.importedAssets ?? []),
      ...(file.imports ?? []),
    ]) {
      visit(imported, fileName);
    }
  };
  for (const path of shellReferences(html)) {
    visit(path.slice(1), SHELL_HTML);
  }
  for (const page of pages) {
    visit(page, 'the page list');
  }
  return [SHELL_PAGE, ...[...files].toSorted().map((fileName) => `/${fileName}`)];
}

/** The file names of the chunks made for a module in `dir` (the app's pages). */
export function pageChunks(bundle: Readonly<Record<string, BundleFile>>, dir: string): string[] {
  return Object.values(bundle)
    .filter(
      (file) =>
        file.type === 'chunk' &&
        typeof file.facadeModuleId === 'string' &&
        isInside(file.facadeModuleId, dir),
    )
    .map((file) => file.fileName)
    .toSorted();
}

function contentOf(file: BundleFile): string | Uint8Array {
  return file.type === 'chunk' ? file.code : file.source;
}

/**
 * The id of a build: the first 16 hex digits of a SHA-256 over the name and content of every
 * output file, the worker and source maps left out (the worker carries the id; a source map
 * changes only with its file). Any change to what a visitor can load gives a new id.
 */
export function buildId(bundle: Readonly<Record<string, BundleFile>>): string {
  const digest = createHash('sha256');
  const entries = Object.entries(bundle)
    .filter(([name]) => name !== SERVICE_WORKER_FILE && !name.endsWith('.map'))
    .toSorted(([a], [b]) => (a < b ? -1 : 1));
  for (const [name, file] of entries) {
    const content = createHash('sha256').update(contentOf(file)).digest('hex');
    digest.update(`${name}\0${content}\n`);
  }
  return digest.digest('hex').slice(0, 16);
}

/** Writes `manifest` into the worker's code in place of the one placeholder; throws on zero or several. */
export function injectManifest(code: string, manifest: OfflineManifest): string {
  const parts = code.split(MANIFEST_PLACEHOLDER);
  if (parts.length !== 2) {
    throw new Error(
      `the service worker must contain ${MANIFEST_PLACEHOLDER} exactly once, found ${String(parts.length - 1)}`,
    );
  }
  return parts.join(JSON.stringify(manifest));
}

/**
 * The Vite plugin: emits `src/sw/sw.ts` as the classic script `/sw.js` (a fixed name: the scope of
 * a worker is the directory of its URL, and `/assets/` would not cover the app) and, once every
 * other file is written, puts the manifest into it. Build only; the dev server has no worker.
 */
export function serviceWorker(): Plugin {
  return {
    name: 'stuffcloud:service-worker',
    apply: 'build',
    // After Vite's own plugins, so that `index.html` is in the bundle.
    enforce: 'post',
    buildStart() {
      this.emitFile({ type: 'chunk', id: SERVICE_WORKER_ENTRY, fileName: SERVICE_WORKER_FILE });
    },
    generateBundle(_options, bundle) {
      const files = bundle as unknown as Record<string, BundleFile>;
      const html = files[SHELL_HTML];
      const worker = bundle[SERVICE_WORKER_FILE];
      if (html?.type !== 'asset' || worker?.type !== 'chunk') {
        this.error(`the build has no ${SHELL_HTML} or no ${SERVICE_WORKER_FILE}`);
      }
      if (worker.imports.length > 0 || worker.dynamicImports.length > 0) {
        this.error(
          `${SERVICE_WORKER_FILE} must be one classic script, it imports ${worker.imports.join(', ')}`,
        );
      }
      const source =
        typeof html.source === 'string' ? html.source : new TextDecoder().decode(html.source);
      const manifest: OfflineManifest = {
        buildId: buildId(files),
        precache: precacheList(source, files, pageChunks(files, PAGES_DIR)),
      };
      worker.code = injectManifest(worker.code, manifest);
    },
  };
}
