import type * as Ort from 'onnxruntime-web';
import { MODEL_SIDE } from './limits.ts';

/**
 * The model of the background remover (ADR 0024): U²-Netp run by ONNX Runtime Web on the CPU
 * (WebAssembly, one thread: no cross-origin isolation is needed). Both files are files of the build,
 * read once per worker through `loadAsset` with their sizes pinned. What the module needs from the
 * outside comes in through `SegmenterDeps`, so the tests run the real model and the failures with
 * stand-ins.
 */

export interface SegmenterDeps {
  /** Loads the runtime's JavaScript. */
  readonly loadOrt: () => Promise<typeof Ort>;
  /** The WebAssembly file of the runtime; reports the bytes read so far. */
  readonly loadRuntime: (onProgress: (loaded: number) => void) => Promise<Uint8Array<ArrayBuffer>>;
  /** The model file; reports the bytes read so far. */
  readonly loadModel: (onProgress: (loaded: number) => void) => Promise<Uint8Array<ArrayBuffer>>;
  /** The size of the runtime file: the progress of the model comes after it. */
  readonly runtimeBytes: number;
}

export interface Segmenter {
  /** Whether the model is loaded in this worker (the next cut needs no download). */
  readonly ready: () => boolean;
  /** Downloads and starts the model; `onProgress` gets the bytes of both files read so far. A failed attempt is not kept. */
  readonly load: (onProgress: (loaded: number) => void) => Promise<void>;
  /** Runs the model on `input` (1 x 3 x side x side) and gives back its matte (side x side). */
  readonly run: (input: Float32Array) => Promise<Float32Array>;
}

export class SegmenterError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'SegmenterError';
  }
}

interface Started {
  readonly ort: typeof Ort;
  readonly model: Ort.InferenceSession;
}

export function createSegmenter(deps: SegmenterDeps): Segmenter {
  let started: Promise<Started> | undefined;
  let ready = false;

  async function start(onProgress: (loaded: number) => void): Promise<Started> {
    const ort = await deps.loadOrt();
    const runtime = await deps.loadRuntime(onProgress);
    const file = await deps.loadModel((loaded) => {
      onProgress(deps.runtimeBytes + loaded);
    });
    // One thread, no helper worker: the page is not cross-origin isolated, and a job already runs in a worker of its own.
    ort.env.wasm.numThreads = 1;
    ort.env.wasm.proxy = false;
    ort.env.wasm.wasmBinary = runtime;
    const model = await ort.InferenceSession.create(file, {
      executionProviders: ['wasm'],
      graphOptimizationLevel: 'all',
    });
    return { ort, model };
  }

  return {
    ready: () => ready,
    load: async (onProgress) => {
      if (started === undefined) {
        const attempt = start(onProgress);
        started = attempt;
        attempt.then(
          () => {
            ready = true;
          },
          () => {
            started = undefined;
          },
        );
      }
      await started;
    },
    run: async (input) => {
      if (started === undefined) {
        throw new SegmenterError('the model is not loaded');
      }
      const { ort, model } = await started;
      const [name] = model.inputNames;
      const [output] = model.outputNames;
      if (name === undefined || output === undefined) {
        throw new SegmenterError('the model has no input or output');
      }
      const result = await model.run({
        [name]: new ort.Tensor('float32', input, [1, 3, MODEL_SIDE, MODEL_SIDE]),
      });
      const matte = result[output]?.data;
      if (!(matte instanceof Float32Array) || matte.length !== MODEL_SIDE * MODEL_SIDE) {
        throw new SegmenterError('the model answered with something other than a matte');
      }
      // The tensor's buffer belongs to the runtime: keep a copy.
      return Float32Array.from(matte);
    },
  };
}
