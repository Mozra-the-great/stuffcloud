// The measurement behind the addendum of ADR 0022 on grey pictures with a colour profile (issue #353): what they
// give when they are shrunk and saved again in each of the ways that were compared. The browsers write no JPEG with one
// component, and a colour space of one component needs one. The pages are made here by code
// (tests/pdf-compress-fixtures.ts); one row a page, old coding, way and preset is printed as JSON, in a few seconds:
//
//   node perf/pdf-compress-grey.ts [--mozjpeg <folder of the unpacked @jsquash/jpeg package>]
//
// The package is not a dependency of this repository: `npm pack @jsquash/jpeg` in a folder of its own.

import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { Raster } from '../src/images/raster.ts';
import { resizeRaster } from '../src/images/resample.ts';
import { encodeGreyJpeg } from '../src/tools/pdf-compress/grey-jpeg.ts';
import { PRESET_IDS, PRESETS } from '../src/tools/pdf-compress/presets.ts';
import { psnr } from '../src/tools/pdf-compress/quality.ts';
import { nodeCodec } from '../tests/pdf-compress-codec.ts';
import { scanPicture } from '../tests/pdf-compress-fixtures.ts';
import { flate } from '../tests/picture-kinds.ts';

const DPI = 300;
const SIZE = { width: 1240, height: 1748 };

const round = (value: number): number => Math.round(value * 10) / 10;

/** A scanned page whose three samples are the same. */
function greyPage(photograph: boolean): Raster {
  const { data, ...size } = scanPicture({ ...SIZE, seed: 7001, photograph, gray: true });
  const grey = new Uint8ClampedArray(data.length);
  for (let at = 0; at < data.length; at += 4) {
    grey.fill(data[at] ?? 0, at, at + 3);
    grey[at + 3] = 255;
  }
  return { ...size, data: grey };
}

const samplesOf = ({ data }: Raster): Uint8Array =>
  Uint8Array.from({ length: data.length / 4 }, (_, at) => data[at * 4] ?? 0);

type Encoder = (raster: Raster, quality: number) => Promise<Uint8Array>;

/** MozJPEG in WebAssembly, set to one component. */
async function mozJpeg(folder: string): Promise<Encoder> {
  const code = join(resolve(folder), 'codec', 'enc', 'mozjpeg_enc');
  const { default: create } = (await import(pathToFileURL(`${code}.js`).href)) as {
    default: (options: object) => Promise<{
      encode: (
        data: Uint8ClampedArray,
        width: number,
        height: number,
        options: object,
      ) => Uint8Array;
    }>;
  };
  const module = await create({ noInitialRun: true, wasmBinary: readFileSync(`${code}.wasm`) });
  return ({ data, width, height }, quality) =>
    Promise.resolve(
      Uint8Array.from(
        module.encode(data, width, height, {
          quality,
          baseline: false,
          arithmetic: false,
          progressive: true,
          optimize_coding: true,
          smoothing: 0,
          color_space: 1,
          quant_table: 3,
          trellis_multipass: false,
          trellis_opt_zero: false,
          trellis_opt_table: false,
          trellis_loops: 1,
          auto_subsample: true,
          chroma_subsample: 2,
          separate_chroma_quality: false,
          chroma_quality: quality,
        }),
      ),
    );
}

const at = process.argv.indexOf('--mozjpeg');
const folder = at === -1 ? undefined : process.argv[at + 1];
const ways: Record<string, Encoder> = {
  'one component, own encoder': (raster, quality) =>
    Promise.resolve(encodeGreyJpeg(raster, quality)),
  'three components (after a conversion to sRGB)': nodeCodec.encodeJpeg,
  ...(folder === undefined ? {} : { 'one component, MozJPEG': await mozJpeg(folder) }),
};

const rows: string[] = [];
for (const [page, photograph] of [
  ['text', false],
  ['photograph', true],
] as const) {
  const source = greyPage(photograph);
  const olds = {
    Flate: flate(samplesOf(source)).length,
    'JPEG, quality 90': encodeGreyJpeg(source, 90).length,
    'JPEG, quality 75': encodeGreyJpeg(source, 75).length,
  };
  for (const id of PRESET_IDS) {
    const { dpi, quality, minPsnr, maxShare } = PRESETS[id];
    const size = (side: number): number => Math.round((side * dpi) / DPI);
    const small = resizeRaster(source, size(source.width), size(source.height));
    const results: [string, number, number, number][] = [
      ['samples in Flate, no loss', flate(samplesOf(small)).length, Infinity, 0],
    ];
    for (const [way, encode] of Object.entries(ways)) {
      const started = performance.now();
      const bytes = await encode(small, quality);
      const ms = performance.now() - started;
      const loss = psnr(small, await nodeCodec.decodeJpeg(Uint8Array.from(bytes)));
      results.push([way, bytes.length, loss, ms]);
      if (way.includes('Moz')) {
        // MozJPEG gives up some detail for its size: what the own encoder needs for the same loss.
        let lower = quality;
        let same = encodeGreyJpeg(small, lower);
        while (lower > 1 && psnr(small, await nodeCodec.decodeJpeg(same)) > loss) {
          lower -= 1;
          same = encodeGreyJpeg(small, lower);
        }
        results.push([`own encoder at that loss (${String(lower)})`, same.length, loss, 0]);
      }
    }
    for (const [way, after, loss, ms] of results) {
      const saved = Object.fromEntries(
        Object.entries(olds).map(([old, before]) => [
          old,
          `${String(round(100 - (100 * after) / before))} %${after <= before * maxShare ? '' : ' (kept)'}`,
        ]),
      );
      const quality = { psnr: String(round(loss)), enough: !(loss < minPsnr) };
      rows.push(JSON.stringify({ page, preset: id, way, after, saved, ...quality, ms: round(ms) }));
    }
  }
  rows.push(JSON.stringify({ page, before: olds }));
}
process.stdout.write(`[\n  ${rows.join(',\n  ')}\n]\n`);
