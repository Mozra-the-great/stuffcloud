import { describe, expect, it } from 'vitest';
import {
  MODEL_MEAN,
  MODEL_SIDE,
  MODEL_SPREAD,
  SHARP_CENTRE,
  SHARP_STEEPNESS,
} from '../../src/tools/image-background/limits.ts';
import { cutOut, modelInput, normaliseMatte } from '../../src/tools/image-background/matte.ts';
import { flat, noise, pixelAt, random, rasterOf, whole } from '../raster-helpers.ts';

const PLANE = MODEL_SIDE * MODEL_SIDE;

/** A matte of the model side whose cell (x, y) is `cell(x, y)`. */
function matteOf(cell: (x: number, y: number) => number): Float32Array {
  const matte = new Float32Array(PLANE);
  for (let y = 0; y < MODEL_SIDE; y += 1) {
    for (let x = 0; x < MODEL_SIDE; x += 1) {
      matte[y * MODEL_SIDE + x] = cell(x, y);
    }
  }
  return matte;
}

function constant(value: number): Float32Array {
  return matteOf(() => value);
}

function alphas(raster: { data: Uint8ClampedArray }): number[] {
  return Array.from(raster.data).filter((_, at) => at % 4 === 3);
}

describe('the numbers of the model', () => {
  it('are the ones U²-Net was trained with', () => {
    expect(MODEL_SIDE).toBe(320);
    expect(MODEL_MEAN).toEqual([0.485, 0.456, 0.406]);
    expect(MODEL_SPREAD).toEqual([0.229, 0.224, 0.225]);
    expect([SHARP_CENTRE, SHARP_STEEPNESS]).toEqual([0.5, 4]);
  });
});

describe('modelInput', () => {
  it('is three planes of the model side, red then green then blue', () => {
    const input = modelInput(flat(4, 4, [255, 0, 51, 255]));
    expect(input).toBeInstanceOf(Float32Array);
    expect(input).toHaveLength(3 * PLANE);
    // The brightest value of the picture is scaled to 1 (here the red channel), then each channel is normalised.
    const expected = [(1 - 0.485) / 0.229, (0 - 0.456) / 0.224, (51 / 255 - 0.406) / 0.225];
    for (const at of [0, 1, PLANE - 1]) {
      for (const channel of [0, 1, 2]) {
        expect(input[channel * PLANE + at]).toBeCloseTo(expected[channel] ?? 0, 4);
      }
    }
  });

  it('does not depend on how bright the picture is, only on how its colours relate', () => {
    const bright = modelInput(flat(3, 3, [200, 100, 50, 255]));
    const dim = modelInput(flat(3, 3, [100, 50, 25, 255]));
    for (const at of [0, PLANE, 2 * PLANE, 3 * PLANE - 1]) {
      expect(dim[at]).toBeCloseTo(bright[at] ?? 0, 4);
    }
  });

  it('takes the brightest value from every channel of every pixel, the blue of the last pixel too', () => {
    // Only the last pixel of the picture is not black, and it is only blue: the scale is that blue.
    const last = MODEL_SIDE - 1;
    const input = modelInput(
      rasterOf(MODEL_SIDE, MODEL_SIDE, (x, y) =>
        x === last && y === last ? [0, 0, 200, 255] : [0, 0, 0, 255],
      ),
    );
    expect(input[3 * PLANE - 1]).toBeCloseTo((1 - 0.406) / 0.225, 4);
    expect(input[PLANE - 1]).toBeCloseTo(-0.485 / 0.229, 4);
  });

  it('scales a black picture by 1 instead of dividing by nothing', () => {
    const input = modelInput(flat(2, 2, [0, 0, 0, 255]));
    expect(input[0]).toBeCloseTo(-0.485 / 0.229, 4);
    expect(input[PLANE]).toBeCloseTo(-0.456 / 0.224, 4);
    expect(input[2 * PLANE]).toBeCloseTo(-0.406 / 0.225, 4);
    expect(Array.from(input).every((value) => Number.isFinite(value))).toBe(true);
  });

  it('lays transparent places on white, and leaves opaque places as they are', () => {
    const half = rasterOf(2, 1, (x) => (x === 0 ? [0, 0, 0, 255] : [0, 0, 0, 0]));
    const input = modelInput(half);
    // The left edge is the black pixel, the right edge the transparent one, which counts as white.
    expect(input[0]).toBeCloseTo(-0.485 / 0.229, 3);
    expect(input[MODEL_SIDE - 1]).toBeCloseTo((1 - 0.485) / 0.229, 3);
    expect(input[PLANE + MODEL_SIDE - 1]).toBeCloseTo((1 - 0.456) / 0.224, 3);
    expect(input[2 * PLANE + MODEL_SIDE - 1]).toBeCloseTo((1 - 0.406) / 0.225, 3);
    const clear = modelInput(flat(2, 2, [10, 20, 30, 0]));
    expect(clear[0]).toBeCloseTo((1 - 0.485) / 0.229, 4);
  });

  it('lays a half transparent colour on white in proportion', () => {
    // Black at 128 of 255 over white is 127 of 255; the white half of the picture is the brightest value, 255.
    const mixed = modelInput(
      rasterOf(64, 64, (x) => (x < 32 ? [0, 0, 0, 128] : [255, 255, 255, 255])),
    );
    const left = 160 * MODEL_SIDE + 20;
    const right = 160 * MODEL_SIDE + 300;
    expect(mixed[left]).toBeCloseTo((127 / 255 - 0.485) / 0.229, 3);
    expect(mixed[PLANE + left]).toBeCloseTo((127 / 255 - 0.456) / 0.224, 3);
    expect(mixed[2 * PLANE + left]).toBeCloseTo((127 / 255 - 0.406) / 0.225, 3);
    expect(mixed[right]).toBeCloseTo((1 - 0.485) / 0.229, 3);
  });

  it('stretches the picture over the square without turning it', () => {
    const wide = rasterOf(4, 2, (x) => [x * 60, 0, 0, 255]);
    const input = modelInput(wide);
    expect(input[0]).toBeLessThan(input[MODEL_SIDE - 1] ?? 0);
    expect(input[0]).toBeCloseTo(input[(MODEL_SIDE - 1) * MODEL_SIDE] ?? 0, 4);
    const tall = rasterOf(2, 4, (_x, y) => [y * 60, 0, 0, 255]);
    const upright = modelInput(tall);
    expect(upright[0]).toBeLessThan(upright[(MODEL_SIDE - 1) * MODEL_SIDE] ?? 0);
    expect(upright[0]).toBeCloseTo(upright[MODEL_SIDE - 1] ?? 0, 4);
  });

  it('never changes the picture it is given', () => {
    const next = random(3_001);
    const picture = noise(next, 9, 7, true);
    const before = Array.from(picture.data);
    modelInput(picture);
    expect(Array.from(picture.data)).toEqual(before);
  });
});

describe('normaliseMatte', () => {
  it('stretches the values to run from 0 to 1', () => {
    expect(Array.from(normaliseMatte(new Float32Array([0.2, 0.4, 0.6])))).toEqual([
      0,
      expect.closeTo(0.5, 5),
      1,
    ]);
    expect(Array.from(normaliseMatte(new Float32Array([-1, 0, 3])))).toEqual([
      0,
      expect.closeTo(0.25, 5),
      1,
    ]);
    expect(Array.from(normaliseMatte(new Float32Array([0, 1])))).toEqual([0, 1]);
  });

  it('gives zeros for a matte that is flat, and for an empty one', () => {
    expect(Array.from(normaliseMatte(new Float32Array([0.7, 0.7, 0.7])))).toEqual([0, 0, 0]);
    expect(Array.from(normaliseMatte(new Float32Array([1])))).toEqual([0]);
    expect(Array.from(normaliseMatte(new Float32Array([])))).toEqual([]);
  });

  it('makes a new array and leaves the old one as it was', () => {
    const output = new Float32Array([0.25, 0.5, 1]);
    const normalised = normaliseMatte(output);
    expect(normalised).not.toBe(output);
    expect(Array.from(output)).toEqual([0.25, 0.5, 1]);
  });
});

describe('cutOut', () => {
  it('multiplies the opacity of every pixel by the matte and leaves the colours alone', () => {
    const raster = rasterOf(3, 2, (x, y) => [x * 20, y * 30, 7, 200]);
    const out = cutOut(raster, constant(0.5), 'soft');
    expect(out).toBe(raster);
    expect(alphas(out)).toEqual(Array.from({ length: 6 }, () => 100));
    expect(pixelAt(out, 2, 1)).toEqual([40, 30, 7, 100]);
  });

  it('keeps what the matte says is the subject and removes the rest, in both kinds of edge', () => {
    for (const edges of ['soft', 'sharp'] as const) {
      expect(alphas(cutOut(flat(5, 4, [1, 2, 3, 255]), constant(1), edges))).toEqual(
        Array.from({ length: 20 }, () => 255),
      );
      expect(alphas(cutOut(flat(5, 4, [1, 2, 3, 255]), constant(0), edges))).toEqual(
        Array.from({ length: 20 }, () => 0),
      );
    }
  });

  it('keeps the gradient of the model with a soft edge', () => {
    expect(alphas(cutOut(flat(2, 2, [0, 0, 0, 255]), constant(0.75), 'soft'))).toEqual([
      191, 191, 191, 191,
    ]);
    expect(alphas(cutOut(flat(2, 2, [0, 0, 0, 255]), constant(0.25), 'soft'))).toEqual([
      64, 64, 64, 64,
    ]);
  });

  it('cuts at the middle with a sharp edge, on a slope four times as steep as the matte', () => {
    const at = (value: number): number[] =>
      alphas(cutOut(flat(2, 2, [0, 0, 0, 255]), constant(value), 'sharp'));
    expect(at(0.5)).toEqual([128, 128, 128, 128]);
    // 0.5625: (0.5625 - 0.5) * 4 + 0.5 = 0.75.
    expect(at(0.5625)).toEqual([191, 191, 191, 191]);
    expect(at(0.4375)).toEqual([64, 64, 64, 64]);
    expect(at(0.625)).toEqual([255, 255, 255, 255]);
    expect(at(0.75)).toEqual([255, 255, 255, 255]);
    expect(at(0.375)).toEqual([0, 0, 0, 0]);
    expect(at(0.25)).toEqual([0, 0, 0, 0]);
  });

  it('makes the slope of a sharp edge steeper for a larger picture, by the width or by the height', () => {
    const alphaOf = (width: number, height: number): number =>
      pixelAt(cutOut(flat(width, height, [0, 0, 0, 255]), constant(0.5625), 'sharp'), 0, 0)[3];
    // Up to four times the model side the slope is the least one (0.5625 gives 191); beyond it grows with the size.
    expect(alphaOf(1280, 1)).toBe(191);
    expect(alphaOf(1, 1280)).toBe(191);
    expect(alphaOf(1600, 1)).toBe(207);
    expect(alphaOf(1, 1600)).toBe(207);
    expect(alphaOf(3200, 1)).toBe(255);
    expect(alphaOf(1, 3200)).toBe(255);
  });

  it('stretches the matte over the picture, along x and along y', () => {
    const ramp = matteOf((x) => x / (MODEL_SIDE - 1));
    const wide = cutOut(flat(MODEL_SIDE, 2, [0, 0, 0, 255]), ramp, 'soft');
    // The picture has the size of the matte: every pixel is its cell.
    for (const x of [0, 1, 100, 318, 319]) {
      expect(pixelAt(wide, x, 1)[3]).toBe(Math.round((255 * x) / (MODEL_SIDE - 1)));
    }
    const down = matteOf((_x, y) => y / (MODEL_SIDE - 1));
    const tall = cutOut(flat(2, MODEL_SIDE, [0, 0, 0, 255]), down, 'soft');
    for (const y of [0, 1, 100, 318, 319]) {
      expect(pixelAt(tall, 1, y)[3]).toBe(Math.round((255 * y) / (MODEL_SIDE - 1)));
    }
  });

  it('smooths between the cells when the picture is larger than the matte, and keeps the ends', () => {
    const ramp = matteOf((x) => x / (MODEL_SIDE - 1));
    const large = cutOut(flat(MODEL_SIDE * 3, 1, [0, 0, 0, 255]), ramp, 'soft');
    const row = Array.from({ length: MODEL_SIDE * 3 }, (_, x) => pixelAt(large, x, 0)[3]);
    expect(row[0]).toBe(0);
    expect(row.at(-1)).toBe(255);
    for (let x = 1; x < row.length; x += 1) {
      expect(row[x]).toBeGreaterThanOrEqual(row[x - 1] ?? 0);
    }
    // The middle of the picture is the middle of the matte.
    expect(row[MODEL_SIDE * 1.5]).toBeCloseTo(128, -1);
    expect(new Set(row).size).toBeGreaterThan(200);
  });

  it('averages the cells when the picture is smaller than the matte', () => {
    const ramp = matteOf((x) => x / (MODEL_SIDE - 1));
    const small = cutOut(flat(8, 1, [0, 0, 0, 255]), ramp, 'soft');
    for (let x = 0; x < 8; x += 1) {
      // The centre of pixel x lies at cell (x + 0.5) * 40 - 0.5 of the matte.
      const cell = (x + 0.5) * 40 - 0.5;
      expect(pixelAt(small, x, 0)[3]).toBeCloseTo((255 * cell) / (MODEL_SIDE - 1), 0);
    }
  });

  it('uses both rows and both columns of the four cells around a point', () => {
    const matte = matteOf((x, y) => (x === 0 && y === 0 ? 1 : 0));
    const out = cutOut(flat(MODEL_SIDE * 2, MODEL_SIDE * 2, [0, 0, 0, 255]), matte, 'soft');
    // Pixel (0, 0) lies a quarter of a cell before cell (0, 0), clamped to it: the whole of it.
    expect(pixelAt(out, 0, 0)[3]).toBe(255);
    // Pixel (1, 1) is half a cell from the centre of cell (0, 0) in both directions: 1/4 of it.
    expect(pixelAt(out, 1, 1)[3]).toBeCloseTo(255 * 0.75 * 0.75, 0);
    expect(pixelAt(out, 1, 0)[3]).toBeCloseTo(255 * 0.75, 0);
    expect(pixelAt(out, 0, 1)[3]).toBeCloseTo(255 * 0.75, 0);
    expect(pixelAt(out, 100, 100)[3]).toBe(0);
  });

  it('never makes a pixel more opaque, and a transparent pixel stays transparent', () => {
    const next = random(3_002);
    for (let run = 0; run < 40; run += 1) {
      const raster = noise(next, whole(next, 1, 30), whole(next, 1, 30), true);
      const before = alphas(raster);
      const matte = matteOf(() => next());
      const out = cutOut(raster, matte, next() < 0.5 ? 'soft' : 'sharp');
      alphas(out).forEach((alpha, at) => {
        expect(alpha).toBeLessThanOrEqual(before[at] ?? 0);
        if (before[at] === 0) {
          expect(alpha).toBe(0);
        }
      });
    }
  });
});
