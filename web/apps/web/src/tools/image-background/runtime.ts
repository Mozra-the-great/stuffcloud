import runtimeUrl from 'onnxruntime-web/ort-wasm-simd-threaded.wasm?url';
import modelUrl from '../../assets/models/u2netp.onnx?url';
import { loadAsset } from '../../wasm/load.ts';
import { MODEL_BYTES, RUNTIME_BYTES } from './limits.ts';
import { createSegmenter } from './segmenter.ts';

/**
 * The segmenter the worker uses (ADR 0024). The runtime's JavaScript is a lazy chunk of the worker; the
 * WebAssembly file and the model are files of the build in `/assets` (same origin, never a CDN), read
 * the first time a picture is cut, with the progress reported, and kept by the offline service worker
 * afterwards (ADR 0017).
 */
export const segmenter = createSegmenter({
  loadOrt: () => import('onnxruntime-web/wasm'),
  loadRuntime: (onProgress) => loadAsset(runtimeUrl, { expectedBytes: RUNTIME_BYTES, onProgress }),
  loadModel: (onProgress) => loadAsset(modelUrl, { expectedBytes: MODEL_BYTES, onProgress }),
  runtimeBytes: RUNTIME_BYTES,
});
