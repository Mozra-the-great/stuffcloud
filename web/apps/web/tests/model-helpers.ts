import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { appRoot } from './helpers.ts';

/**
 * The two files the background remover loads (ADR 0024) as the build ships them, read from disk (no
 * network): the model in the repository and the runtime's WebAssembly file of the installed package.
 */

const require = createRequire(import.meta.url);

export const MODEL_PATH = resolve(appRoot, 'src/assets/models/u2netp.onnx');
export const RUNTIME_PATH = require.resolve('onnxruntime-web/ort-wasm-simd-threaded.wasm');

export function bytesOf(path: string): Uint8Array<ArrayBuffer> {
  return new Uint8Array(readFileSync(path));
}
