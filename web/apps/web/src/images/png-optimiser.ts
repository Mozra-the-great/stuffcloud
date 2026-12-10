import wasmUrl from '@jsquash/oxipng/codec/pkg/squoosh_oxipng_bg.wasm?url';
import { loadAsset } from '../wasm/load.ts';
import { instantiateOxipng, type OxipngInstance } from './oxipng-instance.ts';

/**
 * The PNG optimiser: oxipng as WebAssembly, the file `squoosh_oxipng_bg.wasm` of `@jsquash/oxipng`
 * (single-threaded build, ADR 0021). It rewrites a PNG with a better filter and a smaller
 * compressed stream and gives back exactly the same pixels, which is what the canvas encoder of
 * the browser (a fast zlib setting) leaves on the table. The file is a file of the build in
 * `/assets` (same origin), read once per worker. Its size is pinned by a test against the installed
 * package.
 */
export const OXIPNG_WASM_BYTES = 164_172;

/** oxipng's effort, 0 to 6: 2 is its default (the sizes and times of ADR 0021 were measured with it). */
export const OXIPNG_LEVEL = 2;

/** oxipng could not read the picture it was given (the module throws an `Error` with the reason, or traps). */
export class PngOptimiseError extends Error {
  constructor() {
    super('the PNG optimiser could not rewrite the file');
    this.name = 'PngOptimiseError';
  }
}

export interface OptimiserDeps {
  /** Makes a new instance of the compiled module (a fresh memory). */
  readonly instantiate: (module: WebAssembly.Module) => OxipngInstance;
  /** Downloads and compiles the WebAssembly file. */
  readonly compile: () => Promise<WebAssembly.Module>;
}

/** An optimiser that keeps the compiled module; a failed download is not kept, so the next picture tries again. */
export function createPngOptimiser(
  deps: OptimiserDeps,
): (png: Uint8Array) => Promise<Uint8Array<ArrayBuffer>> {
  let compiled: Promise<WebAssembly.Module> | undefined;
  return async (png) => {
    if (compiled === undefined) {
      const attempt = deps.compile();
      compiled = attempt;
      attempt.catch(() => {
        compiled = undefined;
      });
    }
    // Every picture gets a fresh instance: the memory of the last one is let go, and one that trapped is never used again.
    const instance = deps.instantiate(await compiled);
    let out: Uint8Array;
    try {
      // Not lossy: no interlacing, and the colour of fully transparent pixels is left as it is.
      out = instance.optimise(png, OXIPNG_LEVEL, false, false);
    } catch (failure: unknown) {
      // A memory error stays what it is, so the page can tell "out of memory" from "not a PNG".
      if (failure instanceof RangeError) {
        throw failure;
      }
      throw new PngOptimiseError();
    }
    return out.slice();
  };
}

/** The optimiser the worker uses. */
export const optimisePng = createPngOptimiser({
  instantiate: instantiateOxipng,
  compile: async () =>
    WebAssembly.compile(await loadAsset(wasmUrl, { expectedBytes: OXIPNG_WASM_BYTES })),
});
