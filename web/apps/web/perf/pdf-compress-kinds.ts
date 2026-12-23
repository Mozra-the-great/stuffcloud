// The measurement behind the second addendum of ADR 0022 (issue #294): what the picture kinds that
// `pdf-compress` left alone (CCITT, JBIG2, JPEG 2000, indexed, CMYK) give when they are decoded,
// shrunk and saved again. The pictures are made here by code (tests/pdf-compress-fixtures.ts,
// tests/picture-kinds.ts, tests/picture-encoders.ts); one row a picture and preset is printed as JSON.
// It runs in Node with the JPEG encoder of the unit tests, in well under a minute:
//
//   node perf/pdf-compress-kinds.ts [--only bilevel,jpx,indexed,cmyk]

import { resizeRaster } from '../src/images/resample.ts';
import type { Raster } from '../src/images/raster.ts';
import { PRESET_IDS, PRESETS } from '../src/tools/pdf-compress/presets.ts';
import { psnr } from '../src/tools/pdf-compress/quality.ts';
import { nodeCodec } from '../tests/pdf-compress-codec.ts';
import { rawRgb, scanPicture, type Pixels } from '../tests/pdf-compress-fixtures.ts';
import { encodeG4, encodeJbig2, encodeJpeg2000 } from '../tests/picture-encoders.ts';
import {
  drawing,
  evenPalette,
  flate,
  greyPalette,
  ownPalette,
  packSamples,
  threshold,
  toCmyk,
  toIndexed,
  type Palette,
} from '../tests/picture-kinds.ts';

/** Every picture is drawn at this resolution. */
const DPI = 300;
const SIZE = { width: 1240, height: 1748 };

type Row = Readonly<Record<string, string | number>>;
const rows: Row[] = [];

const round = (value: number): number => Math.round(value * 10) / 10;
const saving = (before: number, after: number): number => round(100 - (100 * after) / before);

function rasterOf(pixels: Pixels): Raster {
  return { ...pixels, data: new Uint8ClampedArray(pixels.data) };
}

function greyRaster(width: number, height: number, level: (pixel: number) => number): Raster {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let n = 0; n < width * height; n += 1) {
    data.fill(level(n), n * 4, n * 4 + 3);
    data[n * 4 + 3] = 255;
  }
  return { width, height, data };
}

function shrink(source: Raster, dpi: number): Raster {
  return resizeRaster(
    source,
    Math.round((source.width * dpi) / DPI),
    Math.round((source.height * dpi) / DPI),
  );
}

/** What the tool would do with `source`: shrink it, save it as a JPEG, compare. */
async function asJpeg(
  name: string,
  before: number,
  source: Raster,
  extra: Row = {},
): Promise<void> {
  for (const id of PRESET_IDS) {
    const preset = PRESETS[id];
    const shrunk = shrink(source, preset.dpi);
    const bytes = await nodeCodec.encodeJpeg(shrunk, preset.quality);
    const quality = psnr(shrunk, await nodeCodec.decodeJpeg(bytes));
    rows.push({
      name,
      preset: id,
      before,
      after: bytes.length,
      savedPercent: saving(before, bytes.length),
      psnr: round(quality),
      taken: bytes.length <= before * preset.maxShare && quality >= preset.minPsnr ? 'yes' : 'no',
      ...extra,
    });
  }
}

async function bilevel(): Promise<void> {
  const text = scanPicture({ ...SIZE, seed: 7000 });
  const photo = scanPicture({ ...SIZE, seed: 7001, photograph: true });
  const halftone = toIndexed(photo, Uint8Array.of(255, 255, 255, 0, 0, 0), true);
  for (const [name, picture] of [
    ['text page', threshold(text)],
    ['page with a dithered photograph', { ...SIZE, data: halftone }],
  ] as const) {
    const source = greyRaster(SIZE.width, SIZE.height, (n) => (picture.data[n] === 1 ? 0 : 255));
    for (const [coding, before] of [
      ['CCITT G4', encodeG4(picture).length],
      ['JBIG2', encodeJbig2(picture).length],
    ] as const) {
      await asJpeg(`${coding}, ${name}`, before, source);
      for (const id of PRESET_IDS) {
        // The other way: fewer pixels, still black and white.
        const small = shrink(source, PRESETS[id].dpi);
        const again = threshold({ ...small, data: Uint8Array.from(small.data) });
        const after = (coding === 'JBIG2' ? encodeJbig2 : encodeG4)(again).length;
        const sharp = greyRaster(small.width, small.height, (n) => (again.data[n] === 1 ? 0 : 255));
        rows.push({
          name: `${coding}, ${name}, shrunk in black and white`,
          preset: id,
          before,
          after,
          savedPercent: saving(before, after),
          psnr: round(psnr(small, sharp)),
        });
      }
    }
  }
}

async function jpeg2000(): Promise<void> {
  const pixels = scanPicture({ ...SIZE, seed: 7001, photograph: true });
  const samples = rawRgb(pixels);
  for (const loss of [2, 3, 4]) {
    const file = encodeJpeg2000(samples, SIZE.width, SIZE.height, { components: 3, loss });
    const started = performance.now();
    const decoded = await nodeCodec.decodeJpeg2000(file, 3);
    const decodeMs = Math.round(performance.now() - started);
    const source = greyRaster(SIZE.width, SIZE.height, () => 0);
    for (let n = 0; n < SIZE.width * SIZE.height; n += 1) {
      source.data.set(decoded.subarray(n * 3, n * 3 + 3), n * 4);
    }
    const bitsPerPixel = round((file.length * 8) / (SIZE.width * SIZE.height));
    await asJpeg(`JPEG 2000, ${String(bitsPerPixel)} bits a pixel`, file.length, source, {
      decodeMs,
      psnrOfTheSource: round(psnr(rasterOf(pixels), source)),
    });
  }
}

async function indexed(): Promise<void> {
  const photo = scanPicture({ ...SIZE, seed: 7001, photograph: true });
  const text = scanPicture({ ...SIZE, seed: 7000 });
  const chart = drawing(SIZE.width, SIZE.height, 5);
  const cases: readonly (readonly [string, Pixels, Palette, number, boolean])[] = [
    ['8 bits, photograph, dithered', photo, evenPalette(6, 7, 6), 8, true],
    ['8 bits, photograph, own palette', photo, ownPalette(photo, 256), 8, false],
    ['8 bits, scanned text', text, ownPalette(text, 256), 8, false],
    ['8 bits, drawing', chart, ownPalette(chart, 256), 8, false],
    ['4 bits, photograph, dithered', photo, ownPalette(photo, 16), 4, true],
    ['4 bits, scanned text', text, greyPalette(16), 4, false],
    ['4 bits, drawing', chart, ownPalette(chart, 16), 4, false],
    ['2 bits, scanned text', text, greyPalette(4), 2, false],
    ['2 bits, drawing', chart, evenPalette(4, 1, 1), 2, false],
    ['1 bit, text', text, Uint8Array.of(0, 0, 0, 255, 255, 255), 1, false],
  ];
  for (const [name, pixels, palette, bits, dither] of cases) {
    const samples = toIndexed(pixels, palette, dither);
    const before = flate(packSamples(samples, SIZE.width, SIZE.height, bits)).length;
    const source = greyRaster(SIZE.width, SIZE.height, () => 0);
    let flat = 0;
    for (const [n, index] of samples.entries()) {
      source.data.set(palette.subarray(index * 3, index * 3 + 3), n * 4);
      flat += n % SIZE.width > 0 && samples[n - 1] === index ? 1 : 0;
    }
    await asJpeg(`Indexed, ${name}`, before, source, {
      flatPercent: round((100 * flat) / samples.length),
    });
  }
}

/** The reading of CMYK in the PDF specification (ISO 32000-1, 10.3.5) and the one of pdf.js (a polynomial fitted to a printing profile). */
function cmykReadings(
  samples: Uint8Array,
  width: number,
  height: number,
): readonly [Raster, Raster] {
  const plain = greyRaster(width, height, () => 0);
  const fitted = greyRaster(width, height, () => 0);
  for (let n = 0; n < width * height; n += 1) {
    const [c = 0, m = 0, y = 0, k = 0] = Array.from(
      samples.subarray(n * 4, n * 4 + 4),
      (v) => v / 255,
    );
    plain.data.set(
      [c, m, y].map((ink) => 255 * (1 - Math.min(1, ink + k))),
      n * 4,
    );
    fitted.data.set(
      [
        255 +
          c *
            (-4.387332384609988 * c +
              54.48615194189176 * m +
              18.82290502165302 * y +
              212.25662451639585 * k -
              285.2331026137004) +
          m *
            (1.7149763477362134 * m -
              5.6096736904047315 * y +
              -17.873870861415444 * k -
              5.497006427196366) +
          y * (-2.5217340131683033 * y - 21.248923337353073 * k + 17.5119270841813) +
          k * (-21.86122147463605 * k - 189.48180835922747),
        255 +
          c *
            (8.841041422036149 * c +
              60.118027045597366 * m +
              6.871425592049007 * y +
              31.159100130055922 * k -
              79.2970844816548) +
          m *
            (-15.310361306967817 * m +
              17.575251261109482 * y +
              131.35250912493976 * k -
              190.9453302588951) +
          y * (4.444339102852739 * y + 9.8632861493405 * k - 24.86741582555878) +
          k * (-20.737325471181034 * k - 187.80453709719578),
        255 +
          c *
            (0.8842522430003296 * c +
              8.078677503112928 * m +
              30.89978309703729 * y -
              0.23883238689178934 * k -
              14.183576799673286) +
          m *
            (10.49593273432072 * m +
              63.02378494754052 * y +
              50.606957656360734 * k -
              112.23884253719248) +
          y * (0.03296041114873217 * y + 115.60384449646641 * k - 193.58209356861505) +
          k * (-22.33816807309886 * k - 180.12613974708367),
      ],
      n * 4,
    );
  }
  return [plain, fitted];
}

async function cmyk(): Promise<void> {
  const pixels = scanPicture({ ...SIZE, seed: 7001, photograph: true });
  const samples = toCmyk(pixels);
  const before = flate(samples).length;
  const [plain, fitted] = cmykReadings(samples, SIZE.width, SIZE.height);
  const colour = { psnrBetweenTwoReadersOfTheSameInks: round(psnr(plain, fitted)) };
  await asJpeg('CMYK in Flate, saved as RGB JPEG', before, plain, colour);
  const channel = (c: number): Raster =>
    greyRaster(SIZE.width, SIZE.height, (n) => samples[n * 4 + c] ?? 0);
  // A JPEG of four inks is about four grey ones; this encoder writes empty colour planes too, so it is a little too large.
  let asFile = 0;
  for (const c of [0, 1, 2, 3]) {
    asFile += (await nodeCodec.encodeJpeg(channel(c), 90)).length;
  }
  for (const id of PRESET_IDS) {
    const parts = [0, 1, 2, 3].map((c) => shrink(channel(c), PRESETS[id].dpi));
    const [first] = parts;
    const count = (first?.width ?? 0) * (first?.height ?? 0);
    const packed = new Uint8Array(count * 4);
    for (let n = 0; n < count; n += 1) {
      for (const [c, part] of parts.entries()) {
        packed[n * 4 + c] = part.data[n * 4] ?? 0;
      }
    }
    const after = flate(packed).length;
    for (const [name, size] of [
      ['CMYK in Flate, shrunk, inks kept, Flate', before],
      ['CMYK as JPEG (quality 90, estimate), shrunk, inks kept, Flate', asFile],
    ] as const) {
      rows.push({ name, preset: id, before: size, after, savedPercent: saving(size, after) });
    }
  }
}

const at = process.argv.indexOf('--only');
const only = at === -1 ? undefined : process.argv[at + 1]?.split(',');
for (const [name, run] of Object.entries({ bilevel, jpx: jpeg2000, indexed, cmyk })) {
  if (only === undefined || only.includes(name)) {
    await run();
  }
}
process.stdout.write(`[\n${rows.map((row) => `  ${JSON.stringify(row)}`).join(',\n')}\n]\n`);
