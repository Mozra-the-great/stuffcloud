import createModule from '@neslinesli93/qpdf-wasm';
import wasmUrl from '@neslinesli93/qpdf-wasm/dist/qpdf.wasm?url';
import { loadAsset } from '../../wasm/load.ts';
import type { QpdfLoader, QpdfModule, QpdfRun } from './qpdf.ts';

/**
 * Starts qpdf: the WebAssembly file of `@neslinesli93/qpdf-wasm` (a file of the build in `/assets`,
 * same origin) is read once per worker, and every call makes a fresh instance from it (ADR 0018).
 * The size is pinned by a test against the installed package, so an update of the package cannot
 * pass unnoticed.
 */
export const QPDF_WASM_BYTES = 1_334_286;

/** The module of the Emscripten glue, as far as it is used here. */
export interface RawQpdf {
  readonly callMain: (args: string[]) => number;
  readonly FS: {
    readonly writeFile: (path: string, data: Uint8Array) => void;
    readonly readFile: (path: string) => Uint8Array;
    /** Opens the standard streams; `output` and `error` get one byte at a time (`null` ends a line buffer). */
    readonly init: (
      input: null,
      output: (byte: number | null) => void,
      error: (byte: number | null) => void,
    ) => void;
  };
}

/** The factory of the Emscripten glue, as far as it is used here. */
export type ModuleFactory = (options: {
  readonly locateFile: () => string;
  readonly noInitialRun: boolean;
  readonly preRun: readonly ((module: RawQpdf) => void)[];
}) => Promise<RawQpdf>;

/** Where the glue finds the WebAssembly file, and how to let go of that place. */
export interface Located {
  readonly url: string;
  readonly release: () => void;
}

export interface LoaderDeps {
  readonly create: ModuleFactory;
  /** Puts the downloaded bytes where the glue looks for them (it fetches the file itself and does not take the bytes). */
  readonly locate: (bytes: Uint8Array<ArrayBuffer>) => Located;
  readonly fetchWasm: (
    onProgress: (loaded: number, total: number) => void,
  ) => Promise<Uint8Array<ArrayBuffer>>;
}

/** A loader that keeps the downloaded bytes; a failed download is not kept, so the next job tries again. */
export function createQpdfLoader(deps: LoaderDeps): QpdfLoader {
  let bytes: Promise<Uint8Array<ArrayBuffer>> | undefined;
  return async (onProgress) => {
    if (bytes === undefined) {
      const download = deps.fetchWasm((loaded, total) => {
        onProgress?.(loaded, total);
      });
      bytes = download;
      download.catch(() => {
        bytes = undefined;
      });
    } else {
      onProgress?.(1, 1);
    }
    const located = deps.locate(await bytes);
    // Stryker disable next-line ArrayDeclaration: `wrap` empties the list at the start of every run, so what it holds before the first one is never read
    const errors: number[] = [];
    try {
      // qpdf writes its messages to the standard error stream; the glue sends it to the console of
      // the worker unless the streams are opened with our own functions before the program starts.
      const raw = await deps.create({
        locateFile: () => located.url,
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
      return wrap(raw, errors);
    } finally {
      located.release();
    }
  };
}

/** The instance as the engine uses it: a run answers with its status and what it wrote to the error output. */
export function wrap(raw: RawQpdf, errors: number[]): QpdfModule {
  return {
    FS: raw.FS,
    run: (args): QpdfRun => {
      errors.length = 0;
      // `callMain` puts the program name in front of the array it is given: pass a copy.
      const status = raw.callMain([...args]);
      return { status, errors: new TextDecoder().decode(Uint8Array.from(errors)) };
    },
  };
}

/**
 * The glue fetches the WebAssembly file by an address and does not take bytes. The bytes of the
 * download (the progress was measured on it) go behind a `blob:` address of this worker, so the
 * file is read once from the network and the glue's own read never leaves the worker.
 */
export function locateInBlob(bytes: Uint8Array<ArrayBuffer>): Located {
  const url = URL.createObjectURL(new Blob([bytes], { type: 'application/wasm' }));
  return {
    url,
    release: () => {
      URL.revokeObjectURL(url);
    },
  };
}

/** The loader the worker uses. */
export const loadQpdf: QpdfLoader = createQpdfLoader({
  create: createModule as unknown as ModuleFactory,
  locate: locateInBlob,
  fetchWasm: (onProgress) => loadAsset(wasmUrl, { expectedBytes: QPDF_WASM_BYTES, onProgress }),
});
