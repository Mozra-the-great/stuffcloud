// Comparison of background-removal models on the fixed test set (ADR 0024): runs one ONNX model through
// ONNX Runtime Web (WebAssembly, one thread, the files of the installed package) on the five generated
// pictures of `perf/background-set.ts` and prints one JSON object: the time of loading the model, the
// time and the memory of the runs, and how well each matte finds the object. Nothing is asserted here
// (the unit tests hold the regression test); the numbers go into the ADR.
//
//   node perf/background-models.ts --model <file.onnx> --kind u2netp
//   node perf/background-models.ts --model <file.onnx> --kind birefnet-lite
//
// `u2netp` is the model of the product and runs through the product's own code (`matte.ts`);
// `birefnet-lite` (fixed input 1024 x 1024, ImageNet normalisation, logits) is only here, for the comparison.

import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import * as ort from 'onnxruntime-web/wasm';
import type { Raster } from '../src/images/raster.ts';
import { resizeRaster } from '../src/images/resample.ts';
import { MODEL_MEAN, MODEL_SIDE, MODEL_SPREAD } from '../src/tools/image-background/limits.ts';
import { modelInput, normaliseMatte } from '../src/tools/image-background/matte.ts';
import { backgroundSet, scoreMatte, SET_HEIGHT, SET_WIDTH } from './background-set.ts';

function argument(name: string): string | undefined {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? undefined : process.argv[at + 1];
}

const modelPath = argument('model');
const kind = argument('kind');
if (modelPath === undefined || (kind !== 'u2netp' && kind !== 'birefnet-lite')) {
  process.stderr.write(
    'usage: node perf/background-models.ts --model <file.onnx> --kind u2netp|birefnet-lite\n',
  );
  process.exit(2);
}

const BIREFNET_SIDE = 1024;

function birefnetInput(raster: Raster): Float32Array {
  const small = resizeRaster(raster, BIREFNET_SIDE, BIREFNET_SIDE);
  const input = new Float32Array(3 * BIREFNET_SIDE * BIREFNET_SIDE);
  for (let pixel = 0; pixel < BIREFNET_SIDE * BIREFNET_SIDE; pixel += 1) {
    for (let channel = 0; channel < 3; channel += 1) {
      input[channel * BIREFNET_SIDE * BIREFNET_SIDE + pixel] =
        ((small.data[pixel * 4 + channel] ?? 0) / 255 - (MODEL_MEAN[channel] ?? 0)) /
        (MODEL_SPREAD[channel] ?? 1);
    }
  }
  return input;
}

/** The matte of `side` x `side` cells (0 to 1) stretched over `width` x `height` pixels, bilinear, as 0 to 255. */
function stretch(matte: Float32Array, side: number): Uint8Array {
  const out = new Uint8Array(SET_WIDTH * SET_HEIGHT);
  for (let y = 0; y < SET_HEIGHT; y += 1) {
    const fy = Math.min(side - 1, Math.max(0, ((y + 0.5) * side) / SET_HEIGHT - 0.5));
    const y0 = Math.floor(fy);
    const y1 = Math.min(side - 1, y0 + 1);
    for (let x = 0; x < SET_WIDTH; x += 1) {
      const fx = Math.min(side - 1, Math.max(0, ((x + 0.5) * side) / SET_WIDTH - 0.5));
      const x0 = Math.floor(fx);
      const x1 = Math.min(side - 1, x0 + 1);
      const at = (row: number, column: number): number => matte[row * side + column] ?? 0;
      const top = at(y0, x0) * (1 - (fx - x0)) + at(y0, x1) * (fx - x0);
      const bottom = at(y1, x0) * (1 - (fx - x0)) + at(y1, x1) * (fx - x0);
      out[y * SET_WIDTH + x] = Math.round((top * (1 - (fy - y0)) + bottom * (fy - y0)) * 255);
    }
  }
  return out;
}

const require = createRequire(import.meta.url);
ort.env.wasm.numThreads = 1;
ort.env.wasm.proxy = false;
ort.env.wasm.wasmBinary = new Uint8Array(
  readFileSync(require.resolve('onnxruntime-web/ort-wasm-simd-threaded.wasm')),
);

const started = performance.now();
const session = await ort.InferenceSession.create(new Uint8Array(readFileSync(modelPath)), {
  executionProviders: ['wasm'],
  graphOptimizationLevel: 'all',
});
const loadMs = Math.round(performance.now() - started);

const side = kind === 'u2netp' ? MODEL_SIDE : BIREFNET_SIDE;
const runs: { name: string; ms: number; iou: number; error: number }[] = [];
let failure: string | undefined;
try {
  for (const { name, raster, mask } of backgroundSet()) {
    const input = kind === 'u2netp' ? modelInput(raster) : birefnetInput(raster);
    const [inputName] = session.inputNames;
    const [outputName] = session.outputNames;
    if (inputName === undefined || outputName === undefined) {
      throw new Error('the model has no input or output');
    }
    const t = performance.now();
    const result = await session.run({
      [inputName]: new ort.Tensor('float32', input, [1, 3, side, side]),
    });
    const ms = Math.round(performance.now() - t);
    const raw = result[outputName]?.data;
    if (!(raw instanceof Float32Array)) {
      throw new Error('the model did not answer with floats');
    }
    const values = kind === 'u2netp' ? raw : raw.map((value) => 1 / (1 + Math.exp(-value)));
    const score = scoreMatte(stretch(normaliseMatte(values), side), mask);
    runs.push({
      name,
      ms,
      iou: Number(score.iou.toFixed(3)),
      error: Number(score.error.toFixed(4)),
    });
  }
} catch (error: unknown) {
  failure = error instanceof Error ? error.message : String(error);
}

const mean = (key: 'ms' | 'iou' | 'error'): number =>
  runs.length === 0
    ? Number.NaN
    : Number((runs.reduce((sum, run) => sum + run[key], 0) / runs.length).toFixed(3));
process.stdout.write(
  `${JSON.stringify(
    {
      kind,
      modelBytes: readFileSync(modelPath).length,
      ort: ort.env.versions,
      loadMs,
      runs,
      mean: { ms: mean('ms'), iou: mean('iou'), error: mean('error') },
      rssMiB: Math.round(process.memoryUsage().rss / 1024 / 1024),
      failure,
    },
    null,
    2,
  )}\n`,
);
