import wasmUrl from 'pdfjs-dist/wasm/openjpeg.wasm?url';
import { loadAsset } from '../../wasm/load.ts';
import { decodeWithOpenJpeg } from './openjpeg-instance.ts';

/**
 * The JPEG 2000 reader of the worker: OpenJPEG as WebAssembly, the file pdf.js ships (ADR 0022). No
 * browser but Safari reads JPEG 2000. The file is one of the build in `/assets` (same origin); it is
 * downloaded when the first picture of this kind comes up, and never for a document without one.
 * Its size is pinned by a test against the installed package.
 */
export const OPENJPEG_WASM_BYTES = 220_817;

/** A reader that keeps the compiled module; a failed download is not kept, so the next picture tries again. */
export function createJpeg2000Decoder(
  compile: () => Promise<WebAssembly.Module>,
): (bytes: Uint8Array, components: number) => Promise<Uint8ClampedArray<ArrayBuffer>> {
  let compiled: Promise<WebAssembly.Module> | undefined;
  return async (bytes, components) => {
    if (compiled === undefined) {
      const attempt = compile();
      compiled = attempt;
      attempt.catch(() => {
        compiled = undefined;
      });
    }
    return decodeWithOpenJpeg(await compiled, bytes, components);
  };
}

/** The reader the worker uses. */
export const decodeJpeg2000 = createJpeg2000Decoder(async () =>
  WebAssembly.compile(await loadAsset(wasmUrl, { expectedBytes: OPENJPEG_WASM_BYTES })),
);
