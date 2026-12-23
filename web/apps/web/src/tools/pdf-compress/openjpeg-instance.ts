/**
 * One instance of OpenJPEG's WebAssembly module (`openjpeg.wasm` of pdf.js) and the call that reads a
 * JPEG 2000 picture with it. pdf.js has its own glue for the file, but it comes with all its other
 * decoders, loads the file by itself and lets the module take up to 2 GiB; this is the small part
 * `_jp2_decode` needs, with a limit of its own and an instance for each picture, so the memory of one
 * is let go before the next and an instance that trapped is never used again (ADR 0022). The names of
 * the exports and imports are the letters the build of pdf.js gave them: they belong to exactly one
 * file, and a test pins its hash.
 */

/** The most memory one picture may take (a picture of 8.7 megapixels takes about 250 MiB). */
export const MAX_MEMORY_BYTES = 1024 * 1024 * 1024;

const WASM_PAGE = 65_536;

/** What the module exports, as far as the call needs it. */
interface OpenJpegExports {
  readonly memory: WebAssembly.Memory;
  readonly start: () => void;
  readonly malloc: (size: number) => number;
  readonly decode: (
    pointer: number,
    size: number,
    components: number,
    indexed: number,
    softMask: number,
    reduce: number,
    pad: number,
  ) => number;
}

/** The module is not the one this code was written for (an update of pdf.js changed its exports). */
export class OpenJpegModuleError extends Error {
  constructor() {
    super('the JPEG 2000 module does not have the expected exports');
    this.name = 'OpenJpegModuleError';
  }
}

/** The picture could not be read: it is damaged, or needs more memory than one may take. */
export class Jpeg2000Error extends Error {
  constructor() {
    super('the JPEG 2000 picture could not be read');
    this.name = 'Jpeg2000Error';
  }
}

function exportsOf(instance: WebAssembly.Instance): OpenJpegExports {
  const { i: memory, j: start, k: malloc, m: decode } = instance.exports;
  if (
    !(memory instanceof WebAssembly.Memory) ||
    typeof start !== 'function' ||
    typeof malloc !== 'function' ||
    typeof decode !== 'function'
  ) {
    throw new OpenJpegModuleError();
  }
  // The checks above are the proof of the type: the module is the one of the package.
  return { memory, start, malloc, decode } as unknown as OpenJpegExports;
}

/** Makes room for at least `size` bytes in all; 1 when it did, 0 when that is more than `limit` or than the browser gives. */
export function growMemory(memory: WebAssembly.Memory, size: number, limit: number): 0 | 1 {
  const now = memory.buffer.byteLength;
  // The module asks for what it needs next, again and again: a fifth more each time keeps the number of copies small.
  const wanted = Math.min(limit, Math.max(size, now * 1.2));
  if (size > limit) {
    return 0;
  }
  try {
    memory.grow(Math.ceil((wanted - now) / WASM_PAGE));
    return 1;
  } catch {
    return 0;
  }
}

/** The samples of the JPEG 2000 picture in `bytes`, `components` bytes a pixel. Throws when it cannot be read. */
export function decodeWithOpenJpeg(
  module: WebAssembly.Module,
  bytes: Uint8Array,
  components: number,
  limit = MAX_MEMORY_BYTES,
): Uint8ClampedArray<ArrayBuffer> {
  let samples: Uint8ClampedArray<ArrayBuffer> | undefined;
  const instance = new WebAssembly.Instance(module, {
    a: {
      // The text of an error, and of a warning: the answer of the call says enough.
      a: () => undefined,
      e: () => undefined,
      // Writing to and moving in a file: there is none (the numbers are the error codes of the interface).
      b: () => 8,
      d: () => 70,
      c: (size: number) => growMemory(bound.memory, size >>> 0, limit),
      // The picture, in one piece ...
      f: (pointer: number, size: number) => {
        samples = new Uint8ClampedArray(bound.memory.buffer, pointer, size).slice();
      },
      // ... or room for it, and then one component after the other as 32-bit numbers.
      h: (size: number) => {
        samples = new Uint8ClampedArray(size);
      },
      g: (pointer: number, index: number, count: number, pixels: number) => {
        const values = new Int32Array(bound.memory.buffer, pointer, pixels);
        for (const [pixel, value] of values.entries()) {
          if (samples !== undefined) {
            samples[index + pixel * count] = value;
          }
        }
      },
    },
  });
  const bound = exportsOf(instance);
  bound.start();
  const pointer = bound.malloc(bytes.length);
  if (pointer === 0) {
    throw new Jpeg2000Error();
  }
  // The memory may have grown during the call above: the view is taken after it.
  new Uint8Array(bound.memory.buffer).set(bytes, pointer);
  const failed = bound.decode(pointer, bytes.length, components, 0, 0, 0, 1);
  if (failed !== 0 || samples === undefined) {
    throw new Jpeg2000Error();
  }
  return samples;
}
