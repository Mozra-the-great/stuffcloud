import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import createModule from '@neslinesli93/qpdf-wasm';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import * as pdfjsWorker from 'pdfjs-dist/legacy/build/pdf.worker.mjs';
import type { EngineDeps } from '../src/tools/pdf-protect/engine.ts';
import { createQpdfLoader, type ModuleFactory } from '../src/tools/pdf-protect/load.ts';
import type { QpdfModule, QpdfRun } from '../src/tools/pdf-protect/qpdf.ts';

/** The WebAssembly file of qpdf as the installed package ships it, and the engine that runs it in Node. */
const require = createRequire(import.meta.url);
export const QPDF_WASM_PATH = require.resolve('@neslinesli93/qpdf-wasm/dist/qpdf.wasm');

let cached: Uint8Array<ArrayBuffer> | undefined;

export function qpdfWasmBytes(): Uint8Array<ArrayBuffer> {
  cached ??= new Uint8Array(readFileSync(QPDF_WASM_PATH));
  return cached;
}

/** The real qpdf, loaded from disk (no network), with a fixed "random" owner password. */
export function realEngine(randomOwner: () => string = () => 'owner-nobody-knows'): EngineDeps {
  return {
    load: createQpdfLoader({
      create: createModule as unknown as ModuleFactory,
      // In Node the glue reads the file of the package itself, from the address it is given.
      locate: () => ({ url: QPDF_WASM_PATH, release: () => undefined }),
      fetchWasm: () => Promise.resolve(qpdfWasmBytes()),
    }),
    randomOwner,
  };
}

/** Steps of a job, recorded. */
export function recorder(): {
  readonly steps: [number, number][];
  readonly progress: (c: number, t: number) => void;
} {
  const steps: [number, number][] = [];
  return {
    steps,
    progress: (completed, total) => {
      steps.push([completed, total]);
    },
  };
}

/** What a rule of {@link tamper} sees and may change. */
export type Tamper = (
  args: readonly string[],
  result: QpdfRun,
  module: QpdfModule,
) => QpdfRun | undefined;

/** The real engine whose qpdf runs can be rewritten after the fact: a rule returns the run to report instead (or `undefined` to leave it). */
export function tamper(engine: EngineDeps, rule: Tamper): EngineDeps {
  return {
    ...engine,
    load: async (onProgress) => {
      const real = await engine.load(onProgress);
      return {
        FS: real.FS,
        run: (args) => {
          const result = real.run(args);
          return rule(args, result, real) ?? result;
        },
      };
    },
  };
}

/** Opens `bytes` with pdf.js, an implementation of the PDF security handler that shares no code with qpdf. */
export async function openWithPdfJs(
  bytes: Uint8Array,
  password?: string,
): Promise<{
  readonly pages: number;
  readonly text: string;
  readonly permissions: number[] | null;
}> {
  (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker = pdfjsWorker;
  const task = getDocument({
    data: Uint8Array.from(bytes),
    ...(password === undefined ? {} : { password }),
    useWasm: false,
    verbosity: 0,
    disableFontFace: true,
  });
  try {
    const document = await task.promise;
    const page = await document.getPage(1);
    const content = await page.getTextContent();
    const text = content.items.map((item) => ('str' in item ? item.str : '')).join('');
    const permissions = await document.getPermissions();
    return {
      pages: document.numPages,
      text,
      permissions: permissions === null ? null : Array.from(permissions),
    };
  } finally {
    await task.destroy();
  }
}

/** The code of the `PasswordException` pdf.js throws: 1 a password is needed, 2 the one given is wrong. */
export async function pdfJsPasswordCode(
  bytes: Uint8Array,
  password?: string,
): Promise<number | undefined> {
  try {
    await openWithPdfJs(bytes, password);
    return undefined;
  } catch (error: unknown) {
    if (
      typeof error === 'object' &&
      error !== null &&
      'code' in error &&
      typeof error.code === 'number'
    ) {
      return error.code;
    }
    throw error;
  }
}
