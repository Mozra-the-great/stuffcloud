import { inflateSync } from 'node:zlib';
import type { Raster } from '../src/images/raster.ts';

/**
 * A PNG reader for the tests of the converter (non-interlaced, 1 to 8 bits a sample, every colour
 * type): the optimiser (oxipng) chooses the colour type, the bit depth and the filters itself, so
 * "the same pixels" can only be shown by decoding what it wrote the way any reader would.
 */

const SAMPLES: Readonly<Record<number, number>> = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };

function paeth(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  if (pa <= pb && pa <= pc) {
    return a;
  }
  return pb <= pc ? b : c;
}

export function decodePng(file: Uint8Array): Raster {
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  let width = 0;
  let height = 0;
  let depth = 0;
  let type = 0;
  let palette: number[] = [];
  let alphas: number[] = [];
  const parts: Uint8Array[] = [];
  let at = 8;
  while (at < file.length) {
    const length = view.getUint32(at);
    const name = String.fromCharCode(...file.subarray(at + 4, at + 8));
    const body = file.subarray(at + 8, at + 8 + length);
    if (name === 'IHDR') {
      width = view.getUint32(at + 8);
      height = view.getUint32(at + 12);
      depth = body[8] ?? 0;
      type = body[9] ?? 0;
      if (body[12] !== 0) {
        throw new Error('interlaced PNG');
      }
    } else if (name === 'PLTE') {
      palette = [...body];
    } else if (name === 'tRNS') {
      alphas = [...body];
    } else if (name === 'IDAT') {
      parts.push(body);
    }
    at += 12 + length;
  }
  const samples = SAMPLES[type] ?? 1;
  const bits = samples * depth;
  const stride = Math.ceil((width * bits) / 8);
  const step = Math.max(1, bits >> 3);
  const raw = inflateSync(Buffer.concat(parts));
  const rows: Uint8Array[] = [];
  for (let y = 0; y < height; y += 1) {
    const filter = raw[y * (stride + 1)] ?? 0;
    const row = new Uint8Array(raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)));
    const above = rows[y - 1] ?? new Uint8Array(stride);
    for (let x = 0; x < stride; x += 1) {
      const left = x >= step ? (row[x - step] ?? 0) : 0;
      const up = above[x] ?? 0;
      const corner = x >= step ? (above[x - step] ?? 0) : 0;
      const add = [0, left, up, (left + up) >> 1, paeth(left, up, corner)][filter] ?? 0;
      row[x] = ((row[x] ?? 0) + add) & 255;
    }
    rows.push(row);
  }
  const data = new Uint8ClampedArray(width * height * 4);
  const max = (1 << depth) - 1;
  for (let y = 0; y < height; y += 1) {
    const row = rows[y] ?? new Uint8Array(stride);
    for (let x = 0; x < width; x += 1) {
      const sample = (n: number): number => {
        if (depth === 8) {
          return row[x * samples + n] ?? 0;
        }
        const position = (x * samples + n) * depth;
        const shift = 8 - depth - (position % 8);
        return (((row[position >> 3] ?? 0) >> shift) & max) * (depth < 8 ? 255 / max : 1);
      };
      const out = (y * width + x) * 4;
      let colour: number[];
      let alpha: number;
      if (type === 3) {
        const index = depth === 8 ? sample(0) : Math.round(sample(0) / (255 / max));
        colour = [
          palette[index * 3] ?? 0,
          palette[index * 3 + 1] ?? 0,
          palette[index * 3 + 2] ?? 0,
        ];
        alpha = alphas[index] ?? 255;
      } else if (type === 0 || type === 4) {
        colour = [sample(0), sample(0), sample(0)];
        alpha = type === 4 ? sample(1) : 255;
      } else {
        colour = [sample(0), sample(1), sample(2)];
        alpha = type === 6 ? sample(3) : 255;
      }
      data.set([colour[0] ?? 0, colour[1] ?? 0, colour[2] ?? 0, alpha], out);
    }
  }
  return { width, height, data };
}
