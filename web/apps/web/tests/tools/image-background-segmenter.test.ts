import { statSync } from 'node:fs';
import * as ort from 'onnxruntime-web/wasm';
import { describe, expect, it, vi } from 'vitest';
import {
  DOWNLOAD_BYTES,
  MODEL_BYTES,
  MODEL_SIDE,
  RUNTIME_BYTES,
} from '../../src/tools/image-background/limits.ts';
import { cutOut, modelInput, normaliseMatte } from '../../src/tools/image-background/matte.ts';
import {
  createSegmenter,
  SegmenterError,
  type SegmenterDeps,
} from '../../src/tools/image-background/segmenter.ts';
import { backgroundSet, scoreMatte } from '../../perf/background-set.ts';
import { bytesOf, MODEL_PATH, RUNTIME_PATH } from '../model-helpers.ts';

/** The real model and the real runtime, run from disk. */
function realDeps(overrides: Partial<SegmenterDeps> = {}): SegmenterDeps {
  return {
    loadOrt: () => Promise.resolve(ort),
    loadRuntime: (onProgress) => {
      const bytes = bytesOf(RUNTIME_PATH);
      onProgress(bytes.length);
      return Promise.resolve(bytes);
    },
    loadModel: (onProgress) => {
      const bytes = bytesOf(MODEL_PATH);
      onProgress(bytes.length);
      return Promise.resolve(bytes);
    },
    runtimeBytes: RUNTIME_BYTES,
    ...overrides,
  };
}

describe('the pinned sizes', () => {
  it('are the sizes of the files the build ships (an update must change them on purpose)', () => {
    expect(MODEL_BYTES).toBe(statSync(MODEL_PATH).size);
    expect(RUNTIME_BYTES).toBe(statSync(RUNTIME_PATH).size);
    expect(DOWNLOAD_BYTES).toBe(MODEL_BYTES + RUNTIME_BYTES);
  });
});

describe('the real model', () => {
  it('finds the subject of generated pictures: the matte covers the object and little else', async () => {
    const segmenter = createSegmenter(realDeps());
    expect(segmenter.ready()).toBe(false);
    const loaded: number[] = [];
    await segmenter.load((bytes) => loaded.push(bytes));
    expect(segmenter.ready()).toBe(true);
    // The runtime comes first, the model after it: the second report is counted from the end of the first.
    expect(loaded).toEqual([RUNTIME_BYTES, RUNTIME_BYTES + MODEL_BYTES]);
    const set = backgroundSet();
    for (const name of ['blob-gradient', 'star-noise', 'rounded-noise']) {
      const found = set.find((picture) => picture.name === name);
      if (found === undefined) {
        throw new Error(`no picture ${name}`);
      }
      const { raster, mask } = found;
      const output = await segmenter.run(modelInput(raster));
      expect(output).toHaveLength(MODEL_SIDE * MODEL_SIDE);
      const matte = normaliseMatte(output);
      const cut = cutOut({ ...raster, data: new Uint8ClampedArray(raster.data) }, matte, 'soft');
      const alpha = Array.from({ length: mask.length }, (_, at) => cut.data[at * 4 + 3] ?? 0);
      expect(scoreMatte(alpha, mask).iou, name).toBeGreaterThan(0.9);
    }
  }, 60_000);

  it('gives the same matte for the same picture every time', async () => {
    const segmenter = createSegmenter(realDeps());
    await segmenter.load(() => undefined);
    const picture = backgroundSet().find((item) => item.name === 'blob-gradient')?.raster;
    if (picture === undefined) {
      throw new Error('no picture blob-gradient');
    }
    const first = await segmenter.run(modelInput(picture));
    const second = await segmenter.run(modelInput(picture));
    expect(Array.from(second)).toEqual(Array.from(first));
  }, 60_000);

  it('loads once, however often it is asked, and reports progress only to the first caller', async () => {
    const loadOrt = vi.fn(() => Promise.resolve(ort));
    const segmenter = createSegmenter(realDeps({ loadOrt }));
    const first = vi.fn();
    const second = vi.fn();
    await Promise.all([segmenter.load(first), segmenter.load(second)]);
    await segmenter.load(vi.fn());
    expect(loadOrt).toHaveBeenCalledTimes(1);
    expect(first).toHaveBeenCalled();
    expect(second).not.toHaveBeenCalled();
  }, 60_000);
});

describe('the segmenter around it', () => {
  it('refuses to run before it is loaded', async () => {
    const segmenter = createSegmenter(realDeps());
    await expect(segmenter.run(new Float32Array(3))).rejects.toBeInstanceOf(SegmenterError);
    await expect(segmenter.run(new Float32Array(3))).rejects.toThrow(/not loaded/);
  });

  it('is not ready after a failed download and tries again the next time', async () => {
    let attempts = 0;
    const segmenter = createSegmenter(
      realDeps({
        loadModel: (onProgress) => {
          attempts += 1;
          if (attempts === 1) {
            return Promise.reject(new Error('offline'));
          }
          const bytes = bytesOf(MODEL_PATH);
          onProgress(bytes.length);
          return Promise.resolve(bytes);
        },
      }),
    );
    await expect(segmenter.load(() => undefined)).rejects.toThrow('offline');
    expect(segmenter.ready()).toBe(false);
    await segmenter.load(() => undefined);
    expect(segmenter.ready()).toBe(true);
    expect(attempts).toBe(2);
  }, 60_000);

  it('hands a failed runtime or model on as it is', async () => {
    const bad = createSegmenter(
      realDeps({ loadRuntime: () => Promise.reject(new Error('no runtime')) }),
    );
    await expect(bad.load(() => undefined)).rejects.toThrow('no runtime');
    const broken = createSegmenter(
      realDeps({ loadModel: () => Promise.resolve(new Uint8Array([1, 2, 3])) }),
    );
    await expect(broken.load(() => undefined)).rejects.toThrow();
  }, 60_000);

  it('refuses an answer that is not a matte of the model side', async () => {
    const standIn = {
      env: { wasm: {} },
      Tensor: class {
        constructor(
          readonly type: string,
          readonly data: Float32Array,
          readonly dims: readonly number[],
        ) {}
      },
      InferenceSession: {
        create: (): Promise<unknown> =>
          Promise.resolve({
            inputNames: ['in'],
            outputNames: ['out'],
            run: (): Promise<unknown> => Promise.resolve({ out: { data: new Float32Array(5) } }),
          }),
      },
    };
    const segmenter = createSegmenter(
      realDeps({ loadOrt: () => Promise.resolve(standIn as unknown as typeof ort) }),
    );
    await segmenter.load(() => undefined);
    await expect(segmenter.run(new Float32Array(3))).rejects.toThrow(/other than a matte/);
  });

  it('refuses an answer that lacks the output the model names, as an error of its own', async () => {
    const standIn = {
      env: { wasm: {} },
      Tensor: class {
        readonly kind = 'tensor';
      },
      InferenceSession: {
        create: (): Promise<unknown> =>
          Promise.resolve({
            inputNames: ['in'],
            outputNames: ['out'],
            run: (): Promise<unknown> => Promise.resolve({}),
          }),
      },
    };
    const segmenter = createSegmenter(
      realDeps({ loadOrt: () => Promise.resolve(standIn as unknown as typeof ort) }),
    );
    await segmenter.load(() => undefined);
    const failure: unknown = await segmenter
      .run(new Float32Array(3))
      .catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(SegmenterError);
    expect((failure as SegmenterError).name).toBe('SegmenterError');
    expect((failure as SegmenterError).message).toMatch(/other than a matte/);
  });

  it('refuses a model without an input or an output', async () => {
    const make = (inputNames: string[], outputNames: string[]): typeof ort =>
      ({
        env: { wasm: {} },
        Tensor: class {
          readonly kind = 'tensor';
        },
        InferenceSession: {
          create: (): Promise<unknown> => Promise.resolve({ inputNames, outputNames }),
        },
      }) as unknown as typeof ort;
    for (const [inputs, outputs] of [
      [[], ['out']],
      [['in'], []],
    ] as const) {
      const segmenter = createSegmenter(
        realDeps({ loadOrt: () => Promise.resolve(make([...inputs], [...outputs])) }),
      );
      await segmenter.load(() => undefined);
      await expect(segmenter.run(new Float32Array(3))).rejects.toThrow(/no input or output/);
    }
  });

  it('starts the runtime with one thread, without a helper worker, and with the bytes it was given', async () => {
    const wasm: Record<string, unknown> = {};
    let options: unknown;
    const runtime = bytesOf(RUNTIME_PATH);
    const standIn = {
      env: { wasm },
      Tensor: class {
        readonly kind = 'tensor';
      },
      InferenceSession: {
        create: (_file: unknown, given: unknown): Promise<unknown> => {
          options = given;
          return Promise.resolve({ inputNames: ['in'], outputNames: ['out'] });
        },
      },
    };
    const segmenter = createSegmenter(
      realDeps({
        loadOrt: () => Promise.resolve(standIn as unknown as typeof ort),
        loadRuntime: () => Promise.resolve(runtime),
      }),
    );
    await segmenter.load(() => undefined);
    // The very bytes it was given, compared by identity: a deep `toEqual` walks the runtime's megabytes
    // one element at a time and took seconds on a loaded runner (#304).
    expect(Object.keys(wasm).sort()).toEqual(['numThreads', 'proxy', 'wasmBinary']);
    expect(wasm['numThreads']).toBe(1);
    expect(wasm['proxy']).toBe(false);
    expect(wasm['wasmBinary']).toBe(runtime);
    expect(options).toEqual({ executionProviders: ['wasm'], graphOptimizationLevel: 'all' });
  });
});
