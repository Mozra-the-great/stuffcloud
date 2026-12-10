import createModule from '@jsquash/avif/codec/enc/avif_enc.js';
import wasmUrl from '@jsquash/avif/codec/enc/avif_enc.wasm?url';
import { loadAsset } from '../wasm/load.ts';
import { hasTransparency, type Raster } from './raster.ts';

/**
 * The AVIF encoder: libavif with AV1 (aom) as WebAssembly, the file `avif_enc.wasm` of
 * `@jsquash/avif` (single-threaded build, ADR 0021). No browser saves AVIF from a canvas, so this is
 * the one encoder of the image tools that is not the browser's. The file is a file of the build in
 * `/assets` (same origin); it is read once per worker and every picture gets a fresh instance of
 * it, so the memory of a large picture is given back and a failed encode never leaves a broken
 * module behind. The size is pinned by a test against the installed package, so an update of the
 * package cannot pass unnoticed.
 */
export const AVIF_WASM_BYTES = 3_485_872;

/** The encoder options of libavif as the module takes them (all of them must be given). */
export interface AvifOptions {
  readonly quality: number;
  /** -1: the same as `quality`. */
  readonly qualityAlpha: number;
  readonly denoiseLevel: number;
  readonly tileRowsLog2: number;
  readonly tileColsLog2: number;
  readonly speed: number;
  /** 0 grey, 1 4:2:0, 2 4:2:2, 3 4:4:4. */
  readonly subsample: number;
  readonly chromaDeltaQ: boolean;
  readonly sharpness: number;
  readonly enableSharpYUV: boolean;
  /** 0 automatic, 1 PSNR, 2 SSIM. */
  readonly tune: number;
  readonly bitDepth: number;
}

/** The module of the Emscripten glue, as far as it is used here. */
export interface AvifModule {
  readonly encode: (
    data: Uint8Array,
    width: number,
    height: number,
    options: AvifOptions,
  ) => Uint8Array | null;
}

/** What the glue is given to start from a module that is compiled already. */
export interface AvifModuleSetup {
  readonly noInitialRun: boolean;
  readonly instantiateWasm: (
    imports: WebAssembly.Imports,
    done: (instance: WebAssembly.Instance, module: WebAssembly.Module) => void,
  ) => Record<string, never>;
}

/** The factory of the Emscripten glue, as far as it is used here. */
export type AvifModuleFactory = (setup: AvifModuleSetup) => Promise<AvifModule>;

/** The encoder could not make a picture (the module answered with nothing, or the picture is empty). */
export class AvifEncodeError extends Error {
  constructor() {
    super('the AVIF encoder did not produce a file');
    this.name = 'AvifEncodeError';
  }
}

export interface AvifDeps {
  readonly create: AvifModuleFactory;
  /** Downloads and compiles the WebAssembly file (the page shows nothing of it: the first AVIF takes longer). */
  readonly compile: () => Promise<WebAssembly.Module>;
}

/** The speed of libavif: 6 of 0 (slowest) to 10 (fastest), the encoder's own default and what the size measurements of ADR 0021 used. */
export const AVIF_SPEED = 6;

/** The options for a picture: the quality 1 to 100, the opacity at the same quality, 4:2:0 colour. */
export function avifOptions(quality: number, transparent: boolean): AvifOptions {
  return {
    quality,
    qualityAlpha: transparent ? quality : -1,
    denoiseLevel: 0,
    tileRowsLog2: 0,
    tileColsLog2: 0,
    speed: AVIF_SPEED,
    subsample: 1,
    chromaDeltaQ: false,
    sharpness: 0,
    tune: 0,
    enableSharpYUV: false,
    bitDepth: 8,
  };
}

/** An encoder that keeps the compiled module; a failed download is not kept, so the next picture tries again. */
export function createAvifEncoder(
  deps: AvifDeps,
): (raster: Raster, quality: number) => Promise<Uint8Array<ArrayBuffer>> {
  let compiled: Promise<WebAssembly.Module> | undefined;
  return async (raster, quality) => {
    if (compiled === undefined) {
      const attempt = deps.compile();
      compiled = attempt;
      attempt.catch(() => {
        compiled = undefined;
      });
    }
    const module = await compiled;
    // The glue waits for `done` and has no way to hear that the instance could not be made (no memory, a bad import):
    // a failure is handed to the race below, or the job would wait for ever.
    const rejecters: ((reason: unknown) => void)[] = [];
    const failure = new Promise<never>((_, reject) => {
      rejecters.push(reject);
    });
    const instance = await Promise.race([
      deps.create({
        noInitialRun: true,
        instantiateWasm: (imports, done) => {
          // What the glue gets back now is only the (still empty) list of exports.
          void WebAssembly.instantiate(module, imports).then(
            (made) => {
              done(made, module);
            },
            (reason: unknown) => {
              for (const reject of rejecters) {
                reject(reason);
              }
            },
          );
          return {};
        },
      }),
      failure,
    ]);
    const { data, width, height } = raster;
    const out = instance.encode(
      new Uint8Array(data.buffer, data.byteOffset, data.byteLength),
      width,
      height,
      avifOptions(quality, hasTransparency(raster)),
    );
    if (out === null || out.length === 0) {
      throw new AvifEncodeError();
    }
    // A copy: the bytes the module answers with live in its memory, which goes away with the instance.
    return out.slice();
  };
}

/**
 * The factory of the glue. Its own types name a global namespace (`EmscriptenWasm`) that the
 * package does not ship, so they resolve to nothing: the type is given here.
 */
function factoryOf(glue: unknown): AvifModuleFactory {
  return glue as AvifModuleFactory;
}

/** The encoder the worker uses. */
export const encodeAvif = createAvifEncoder({
  create: factoryOf(createModule),
  compile: async () =>
    WebAssembly.compile(await loadAsset(wasmUrl, { expectedBytes: AVIF_WASM_BYTES })),
});
