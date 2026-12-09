import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import createAvifGlue from '@jsquash/avif/codec/enc/avif_enc.js';
import * as oxipngGlue from '@jsquash/oxipng/codec/pkg/squoosh_oxipng.js';
import type { AvifModuleFactory } from '../src/images/avif-encoder.ts';
import type { OxipngGlue } from '../src/images/png-optimiser.ts';

/**
 * The two WebAssembly codecs of the converter as the installed packages ship them, loaded from
 * disk (no network): what the unit tests run to see real AVIF and PNG files come out.
 */

const require = createRequire(import.meta.url);

/** Where the files of the packages are. */
export const AVIF_WASM_PATH = require.resolve('@jsquash/avif/codec/enc/avif_enc.wasm');
export const AVIF_GLUE_PATH = require.resolve('@jsquash/avif/codec/enc/avif_enc.js');
export const OXIPNG_WASM_PATH = require.resolve('@jsquash/oxipng/codec/pkg/squoosh_oxipng_bg.wasm');
export const OXIPNG_GLUE_PATH = require.resolve('@jsquash/oxipng/codec/pkg/squoosh_oxipng.js');

/** The glue's own types name a namespace the package does not ship, so they are given here (as `src/images/avif-encoder.ts` does). */
function factoryOf(glue: unknown): AvifModuleFactory {
  return glue as AvifModuleFactory;
}

export const avifGlue: AvifModuleFactory = factoryOf(createAvifGlue);

export const realOxipngGlue: OxipngGlue = oxipngGlue;

export function compileFile(path: string): Promise<WebAssembly.Module> {
  return WebAssembly.compile(readFileSync(path));
}

export function fileBytes(path: string): Uint8Array<ArrayBuffer> {
  return new Uint8Array(readFileSync(path));
}
