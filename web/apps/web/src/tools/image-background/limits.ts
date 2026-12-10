/**
 * The model and the runtime of the background remover (ADR 0024): sizes pinned by tests against the
 * files of the build, and the numbers of the model's input.
 */

/** `u2netp.onnx` (U²-Netp, Apache-2.0), the file in `src/assets/models`. */
export const MODEL_BYTES = 4_574_861;

/** `ort-wasm-simd-threaded.wasm` of onnxruntime-web 1.31.1 (MIT), run with one thread. */
export const RUNTIME_BYTES = 14_848_852;

/** What the first cut downloads, unpacked: the progress of the download is measured against it. */
export const DOWNLOAD_BYTES = MODEL_BYTES + RUNTIME_BYTES;

/** What the first cut downloads, as the server sends it (gzip; the page says so next to the button). */
export const DOWNLOAD_GZIP_BYTES = 8_100_000;

/** The model takes a square picture of this many pixels a side. */
export const MODEL_SIDE = 320;

/** What the model was trained with: the average and the spread of each colour channel. */
export const MODEL_MEAN: readonly number[] = [0.485, 0.456, 0.406];
export const MODEL_SPREAD: readonly number[] = [0.229, 0.224, 0.225];

/** The steps of one cut besides the download: read, find the subject, cut, save. */
export const STEPS = 4;

/** The longest side of the pictures the page draws. */
export const PREVIEW_SIDE = 1024;

export const EDGES = ['soft', 'sharp'] as const;
export type Edges = (typeof EDGES)[number];
export const DEFAULT_EDGES: Edges = 'soft';

/** Where the cut of the sharp edge sits in the matte (0 to 1), and the least steepness of its slope (1 over the width of the slope, in matte units). */
export const SHARP_CENTRE = 0.5;
export const SHARP_STEEPNESS = 4;
