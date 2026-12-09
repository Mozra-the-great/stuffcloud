import { describe, expect, it } from 'vitest';
import { axisWeights, catmullRom, resizeRaster } from '../../src/tools/image-edit/resample.ts';
import { valueAt } from '../../src/images/raster.ts';
import { flat, item, noise, pixelAt, random, rasterOf, rows, whole } from '../raster-helpers.ts';

/** The weights of one new pixel as a list. */
function weightsOf(
  source: number,
  target: number,
  at: number,
  weights = axisWeights(source, target),
): number[] {
  const offset = valueAt(weights.offset, at);
  return [...weights.values.subarray(offset, offset + valueAt(weights.count, at))];
}

function close(actual: readonly number[], expected: readonly number[]): void {
  expect(actual).toHaveLength(expected.length);
  expected.forEach((value, at) => {
    expect(actual[at]).toBeCloseTo(value, 12);
  });
}

describe('catmullRom', () => {
  it('passes through the second pixel at 0 and the third at 1', () => {
    close(catmullRom(0), [0, 1, 0, 0]);
    close(catmullRom(1), [0, 0, 1, 0]);
  });

  it('weighs the two middle pixels more and the outer two negatively in the middle', () => {
    close(catmullRom(0.5), [-0.0625, 0.5625, 0.5625, -0.0625]);
  });

  it('adds up to 1 everywhere', () => {
    for (let n = 0; n <= 100; n += 1) {
      const sum = catmullRom(n / 100).reduce((all, weight) => all + weight, 0);
      expect(sum).toBeCloseTo(1, 12);
    }
  });
});

describe('axisWeights, shrinking (the area average)', () => {
  it('takes the mean of the pixels a new pixel covers', () => {
    close(weightsOf(4, 2, 0), [0.5, 0.5]);
    close(weightsOf(6, 2, 1), [1 / 3, 1 / 3, 1 / 3]);
    const weights = axisWeights(4, 2);
    expect([...weights.first]).toEqual([0, 2]);
    expect([...weights.count]).toEqual([2, 2]);
    expect([...weights.offset]).toEqual([0, 2]);
  });

  it('weighs a pixel by how much of it is covered', () => {
    // 3 pixels into 2: the first new pixel covers pixel 0 whole and half of pixel 1.
    close(weightsOf(3, 2, 0), [2 / 3, 1 / 3]);
    close(weightsOf(3, 2, 1), [1 / 3, 2 / 3]);
    expect([...axisWeights(3, 2).first]).toEqual([0, 1]);
  });

  it('is the identity for the same size', () => {
    for (let at = 0; at < 5; at += 1) {
      close(weightsOf(5, 5, at), [1]);
      expect(axisWeights(5, 5).first[at]).toBe(at);
    }
  });

  it('adds up to 1, stays inside the pixels and covers each pixel of the source once (seeded random sizes)', () => {
    const next = random(31);
    // Collected, not asserted one by one: hundreds of thousands of checks would be slow.
    const wrong: string[] = [];
    for (let n = 0; n < 300; n += 1) {
      const target = whole(next, 1, 60);
      const source = whole(next, target, 400);
      const weights = axisWeights(source, target);
      const covered = new Float64Array(source);
      for (let at = 0; at < target; at += 1) {
        const first = valueAt(weights.first, at);
        const count = valueAt(weights.count, at);
        const list = weightsOf(source, target, at, weights);
        const total = list.reduce((all, weight) => all + weight, 0);
        if (first < 0 || first + count > source || Math.abs(total - 1) > 1e-12) {
          wrong.push(`${String(source)} -> ${String(target)} at ${String(at)}`);
        }
        list.forEach((weight, tap) => {
          if (!(weight > 0)) {
            wrong.push(`weight ${String(weight)} at ${String(at)}`);
          }
          covered[first + tap] = valueAt(covered, first + tap) + weight;
        });
      }
      // Every source pixel gives the same total to the new pixels: target / source.
      covered.forEach((total) => {
        if (Math.abs(total - target / source) > 1e-9) {
          wrong.push(`coverage ${String(total)} of ${String(source)} -> ${String(target)}`);
        }
      });
    }
    expect(wrong).toEqual([]);
  });
});

/** What enlarging does along an axis, written out for every source pixel: the four taps, the ones past an edge repeating the edge pixel. */
function denseWeights(source: number, target: number): number[][] {
  const scale = source / target;
  return Array.from({ length: target }, (_, at) => {
    const row = new Array<number>(source).fill(0);
    const centre = (at + 0.5) * scale - 0.5;
    const base = Math.floor(centre) - 1;
    const taps = catmullRom(centre - Math.floor(centre));
    taps.forEach((weight, tap) => {
      const pixel = Math.min(source - 1, Math.max(0, base + tap));
      row[pixel] = valueAt(row, pixel) + weight;
    });
    return row;
  });
}

describe('axisWeights, enlarging (Catmull-Rom)', () => {
  it('is the four taps added up per source pixel, the ones past an edge on the edge pixel', () => {
    for (const [source, target] of [
      [1, 2],
      [2, 3],
      [2, 4],
      [3, 5],
      [3, 7],
      [4, 5],
      [5, 40],
      [9, 10],
      [13, 31],
    ] as const) {
      const weights = axisWeights(source, target);
      const expected = denseWeights(source, target);
      for (let at = 0; at < target; at += 1) {
        const first = valueAt(weights.first, at);
        const list = weightsOf(source, target, at, weights);
        const dense = new Array<number>(source).fill(0);
        list.forEach((weight, pixel) => {
          dense[first + pixel] = weight;
        });
        close(dense, item(expected, at));
        // The list reaches from the first tap to the last one, after the clamping.
        const base = Math.floor((at + 0.5) * (source / target) - 0.5) - 1;
        expect(list, `${String(source)} -> ${String(target)} at ${String(at)}`).toHaveLength(
          Math.min(source - 1, base + 3) - Math.max(0, base) + 1,
        );
      }
    }
  });

  it('uses the four pixels around the point, and a pixel itself where the point is on it', () => {
    // 3 times as many pixels: the middle one of each three sits on a source pixel.
    close(weightsOf(4, 12, 4), [0, 1, 0, 0]);
    expect([...axisWeights(4, 12).first].slice(4, 5)).toEqual([0]);
    expect(weightsOf(8, 24, 10)).toHaveLength(4);
  });

  it('repeats the edge pixel for taps past the edge', () => {
    // Source of 2 into 4: the first new pixel's point is at -0.25; taps -2, -1, 0, 1 become 0, 0, 0, 1.
    const weights = weightsOf(2, 4, 0);
    expect(weights).toHaveLength(2);
    const t = 0.75;
    const catmull = catmullRom(t);
    close(weights, [catmull[0] + catmull[1] + catmull[2], catmull[3]]);
    expect(axisWeights(2, 4).first[0]).toBe(0);
    // And the last: taps at the right end.
    const end = weightsOf(2, 4, 3);
    expect(end).toHaveLength(2);
    expect(axisWeights(2, 4).first[3]).toBe(0);
    expect(end.reduce((all, weight) => all + weight, 0)).toBeCloseTo(1, 12);
  });

  it('is one weight of 1 for a source of one pixel', () => {
    for (let at = 0; at < 3; at += 1) {
      close(weightsOf(1, 3, at), [1]);
      expect(axisWeights(1, 3).first[at]).toBe(0);
    }
  });

  it('adds up to 1 and stays inside the source (seeded random sizes)', () => {
    const next = random(32);
    const wrong: string[] = [];
    for (let n = 0; n < 300; n += 1) {
      const source = whole(next, 1, 60);
      const target = whole(next, source + 1, 400);
      const weights = axisWeights(source, target);
      for (let at = 0; at < target; at += 1) {
        const first = valueAt(weights.first, at);
        const count = valueAt(weights.count, at);
        const total = weightsOf(source, target, at, weights).reduce(
          (all, weight) => all + weight,
          0,
        );
        if (first < 0 || first + count > source || count > 4 || Math.abs(total - 1) > 1e-12) {
          wrong.push(`${String(source)} -> ${String(target)} at ${String(at)}`);
        }
      }
    }
    expect(wrong).toEqual([]);
  });
});

describe('resizeRaster', () => {
  it('leaves a pixel that the weights make transparent as transparent black, not as a colour', () => {
    // One opaque pixel among transparent ones: the new pixel between them has a negative weight on it,
    // so the sum of the opacities is below 0 (not just 0) and the colour must not be divided by it.
    const source = rasterOf(8, 1, (x) => (x === 3 ? [200, 100, 50, 255] : [0, 0, 0, 0]));
    const result = resizeRaster(source, 16, 1);
    expect(pixelAt(result, 3, 0)).toEqual([0, 0, 0, 0]);
    for (let x = 0; x < 16; x += 1) {
      const [red, green, blue, alpha] = pixelAt(result, x, 0);
      if (alpha === 0) {
        expect([red, green, blue], `pixel ${String(x)}`).toEqual([0, 0, 0]);
      }
    }
  });
  it('gives the picture itself when the size does not change', () => {
    const source = noise(random(1), 5, 4);
    expect(resizeRaster(source, 5, 4)).toBe(source);
  });

  it('makes the mean of 2 x 2 pixels of a picture half the size', () => {
    const source = rasterOf(4, 2, (x, y) => [x * 40 + y * 4, 100, 200 - x, 255]);
    const result = resizeRaster(source, 2, 1);
    expect(rows(result)).toEqual([
      // (0 + 40 + 4 + 44) / 4 = 22; (80 + 120 + 84 + 124) / 4 = 102
      '22,100,200,255 102,100,198,255',
    ]);
  });

  it('changes one side only: a width alone and a height alone', () => {
    const source = rasterOf(4, 2, (x, y) => [x * 40, y * 100, 0, 255]);
    expect(rows(resizeRaster(source, 2, 2))).toEqual([
      '20,0,0,255 100,0,0,255',
      '20,100,0,255 100,100,0,255',
    ]);
    expect(rows(resizeRaster(source, 4, 1))).toEqual([
      '0,50,0,255 40,50,0,255 80,50,0,255 120,50,0,255',
    ]);
  });

  it('keeps a picture of one colour that colour, at any size and any ratio (seeded random sizes)', () => {
    const next = random(33);
    for (let n = 0; n < 200; n += 1) {
      const color = [whole(next, 0, 255), whole(next, 0, 255), whole(next, 0, 255)] as const;
      const alpha = next() < 0.5 ? 255 : whole(next, 1, 254);
      const source = flat(whole(next, 1, 40), whole(next, 1, 40), [...color, alpha]);
      const width = whole(next, 1, 90);
      const height = whole(next, 1, 90);
      const result = resizeRaster(source, width, height);
      expect([result.width, result.height]).toEqual([width, height]);
      let same = true;
      for (let at = 0; at < width * height; at += 1) {
        same &&= [...color, alpha].every(
          (value, channel) => result.data[at * 4 + channel] === value,
        );
      }
      expect(same, JSON.stringify({ color, alpha, width, height })).toBe(true);
    }
  });

  it('reproduces every source pixel when it is enlarged three times (Catmull-Rom passes through them)', () => {
    const next = random(34);
    const source = noise(next, 5, 4);
    const result = resizeRaster(source, 15, 12);
    for (let y = 0; y < 4; y += 1) {
      for (let x = 0; x < 5; x += 1) {
        expect(pixelAt(result, 3 * x + 1, 3 * y + 1)).toEqual(pixelAt(source, x, y));
      }
    }
  });

  it('never leaves the range of the source when it is enlarged: a sharp edge does not overshoot', () => {
    const source = rasterOf(4, 1, (x) => (x < 2 ? [0, 0, 0, 255] : [255, 255, 255, 255]));
    const result = resizeRaster(source, 40, 1);
    for (let at = 0; at < 40; at += 1) {
      const [red] = pixelAt(result, at, 0);
      expect(red).toBeGreaterThanOrEqual(0);
      expect(red).toBeLessThanOrEqual(255);
    }
    expect(pixelAt(result, 0, 0)[0]).toBe(0);
    expect(pixelAt(result, 39, 0)[0]).toBe(255);
  });

  it('weighs colours by opacity: a transparent pixel does not tint its neighbour', () => {
    const source = rasterOf(2, 1, (x) => (x === 0 ? [255, 0, 0, 0] : [0, 0, 255, 255]));
    expect(rows(resizeRaster(source, 1, 1))).toEqual(['0,0,255,128']);
  });

  it('keeps a picture that is entirely transparent transparent', () => {
    const source = flat(6, 6, [10, 20, 30, 0]);
    const result = resizeRaster(source, 3, 3);
    expect(rows(result).every((line) => line.split(' ').every((cell) => cell === '0,0,0,0'))).toBe(
      true,
    );
    const bigger = resizeRaster(source, 12, 12);
    expect(bigger.data.every((value) => value === 0)).toBe(true);
  });

  it('weighs the opacity of enlarged pixels the same way and ends up transparent only where it was', () => {
    const source = rasterOf(3, 1, (x) => [200, 100, 50, x === 1 ? 0 : 255]);
    const result = resizeRaster(source, 9, 1);
    // The colour of what is visible stays the colour of the picture.
    for (let at = 0; at < 9; at += 1) {
      const [red, green, blue, alpha] = pixelAt(result, at, 0);
      if (alpha > 0) {
        expect([red, green, blue]).toEqual([200, 100, 50]);
      }
    }
    expect(pixelAt(result, 0, 0)[3]).toBe(255);
    expect(pixelAt(result, 4, 0)[3]).toBe(0);
    expect(pixelAt(result, 8, 0)[3]).toBe(255);
  });

  it('is the mean of everything when it is made one pixel (an opaque picture)', () => {
    const source = rasterOf(3, 3, (x, y) => [x * 30 + y * 3, 0, 255, 255]);
    // The mean of x * 30 + y * 3 over 0..2 is 30 + 3 = 33.
    expect(rows(resizeRaster(source, 1, 1))).toEqual(['33,0,255,255']);
  });

  it('does the pass that leaves the smaller picture in between first, the width on a tie', () => {
    // A pass rounds to whole numbers, so the order shows in the last digit. The reference does the
    // same two passes by hand on one channel, in either order.
    const mean = (values: readonly number[]): number => {
      const out = new Uint8ClampedArray(1);
      out[0] = values.reduce((all, value) => all + value, 0) / values.length;
      return out[0];
    };
    const along = (grid: number[][], factor: number, horizontal: boolean): number[][] => {
      if (horizontal) {
        return grid.map((row) =>
          Array.from({ length: row.length / factor }, (_, x) =>
            mean(row.slice(x * factor, (x + 1) * factor)),
          ),
        );
      }
      return Array.from({ length: grid.length / factor }, (_, y) =>
        item(grid, 0).map((_, x) =>
          mean(grid.slice(y * factor, (y + 1) * factor).map((row) => valueAt(row, x))),
        ),
      );
    };
    const source = noise(random(35), 8, 8);
    const grid = Array.from({ length: 8 }, (_, y) =>
      Array.from({ length: 8 }, (_, x) => pixelAt(source, x, y)[0]),
    );
    // [target width, target height, factor across, factor down, the width goes first]
    for (const [width, height, across, down, widthFirst] of [
      [4, 4, 2, 2, true],
      [4, 1, 2, 8, false],
      [1, 4, 8, 2, true],
      [2, 2, 4, 4, true],
      [4, 2, 2, 4, false],
      [2, 4, 4, 2, true],
    ] as const) {
      const first = along(along(grid, across, true), down, false);
      const second = along(along(grid, down, false), across, true);
      const result = resizeRaster(source, width, height);
      const actual = Array.from({ length: height }, (_, y) =>
        Array.from({ length: width }, (_, x) => pixelAt(result, x, y)[0]),
      );
      expect(actual, `${String(width)} x ${String(height)}`).toEqual(widthFirst ? first : second);
    }
    // The two orders do give different pixels here: the test above can tell them apart.
    expect(along(along(grid, 2, true), 8, false)).not.toEqual(
      along(along(grid, 8, false), 2, true),
    );
    expect(along(along(grid, 2, true), 2, false)).not.toEqual(
      along(along(grid, 2, false), 2, true),
    );
  });
});
