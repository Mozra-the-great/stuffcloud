import { describe, expect, it } from 'vitest';
import {
  buildPalette,
  histogramOf,
  nearest,
  pack,
  unpack,
} from '../../src/tools/image-pixelate/palette.ts';
import { rasterOf } from '../raster-helpers.ts';

const RED = pack(255, 0, 0);
const GREEN = pack(0, 255, 0);
const BLUE = pack(0, 0, 255);

function histogram(entries: readonly (readonly [number, number])[]): Map<number, number> {
  return new Map(entries);
}

describe('pack and unpack', () => {
  it('turn a colour into one number and back, channel by channel', () => {
    expect(pack(1, 2, 3)).toBe(0x010203);
    expect(pack(255, 0, 0)).toBe(0xff0000);
    expect(pack(0, 255, 0)).toBe(0x00ff00);
    expect(pack(0, 0, 255)).toBe(0x0000ff);
    expect(unpack(0x010203)).toEqual([1, 2, 3]);
    expect(unpack(0xffffff)).toEqual([255, 255, 255]);
    expect(unpack(0)).toEqual([0, 0, 0]);
    for (const colour of [0, 1, 256, 65536, 0xabcdef, 0xffffff]) {
      expect(pack(...unpack(colour))).toBe(colour);
    }
  });
});

describe('histogramOf', () => {
  it('counts the colours of the opaque pixels and nothing else', () => {
    const grid = rasterOf(3, 2, (x, y) => {
      if (y === 1) {
        // Transparent and nearly opaque pixels are not cells with a colour.
        return x === 0 ? [9, 9, 9, 0] : [7, 7, 7, 254];
      }
      return x === 2 ? [1, 2, 3, 255] : [4, 5, 6, 255];
    });
    expect(histogramOf(grid)).toEqual(
      new Map([
        [pack(4, 5, 6), 2],
        [pack(1, 2, 3), 1],
      ]),
    );
  });

  it('is empty for a picture with no opaque pixel', () => {
    expect(histogramOf(rasterOf(2, 2, () => [1, 1, 1, 0])).size).toBe(0);
  });
});

describe('buildPalette', () => {
  it('keeps colours that fit within the limit, sorted, whatever their counts', () => {
    const palette = buildPalette(
      histogram([
        [BLUE, 1],
        [RED, 100],
        [GREEN, 5],
      ]),
      3,
    );
    expect(palette).toEqual([BLUE, GREEN, RED]);
    expect(buildPalette(histogram([[RED, 1]]), 5)).toEqual([RED]);
    expect(buildPalette(histogram([]), 4)).toEqual([]);
  });

  it('reduces to the average of everything when the limit is one, each colour as often as it occurs', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 3],
        [pack(100, 200, 40), 1],
      ]),
      1,
    );
    expect(palette).toEqual([pack(25, 50, 10)]);
  });

  it('rounds an average to the nearest whole number', () => {
    expect(
      buildPalette(
        histogram([
          [pack(0, 0, 0), 1],
          [pack(1, 1, 1), 1],
        ]),
        1,
      ),
    ).toEqual([pack(1, 1, 1)]);
    expect(
      buildPalette(
        histogram([
          [pack(0, 0, 0), 3],
          [pack(1, 1, 1), 1],
        ]),
        1,
      ),
    ).toEqual([pack(0, 0, 0)]);
  });

  it('cuts two clusters apart and gives each its average', () => {
    const palette = buildPalette(
      histogram([
        [pack(10, 10, 10), 1],
        [pack(14, 10, 10), 1],
        [pack(200, 10, 10), 1],
        [pack(204, 10, 10), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(12, 10, 10), pack(202, 10, 10)]);
  });

  it('cuts along the channel the colours differ in the most, in each of the three channels', () => {
    for (const channel of [0, 1, 2]) {
      const at = (value: number): number => {
        const parts: [number, number, number] = [5, 5, 5];
        parts[channel] = value;
        return pack(...parts);
      };
      const palette = buildPalette(
        histogram([
          [at(0), 1],
          [at(2), 1],
          [at(100), 1],
          [at(102), 1],
        ]),
        2,
      );
      expect(palette).toEqual([at(1), at(101)]);
    }
  });

  it('prefers the first of two equally wide channels', () => {
    // Red and blue are equally wide; a cut along red separates (0,0,0),(0,0,10) from (10,0,10)? No: red goes first.
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 1],
        [pack(0, 0, 10), 1],
        [pack(10, 0, 0), 1],
        [pack(10, 0, 10), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(0, 0, 5), pack(10, 0, 5)]);
  });

  it('cuts at the middle pixel, not at the middle colour', () => {
    // Nine pixels of one dark colour and one of each of two light ones: the dark colour stays alone.
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 9],
        [pack(100, 0, 0), 1],
        [pack(110, 0, 0), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(0, 0, 0), pack(105, 0, 0)]);
  });

  it('cuts at the first colour where half of the pixels are reached', () => {
    // The middle pixel is reached exactly at the second colour (1 + 1 = 2 of 4).
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 1],
        [pack(10, 0, 0), 1],
        [pack(20, 0, 0), 1],
        [pack(30, 0, 0), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(5, 0, 0), pack(25, 0, 0)]);
  });

  it('keeps one colour on each side of a cut even when the first colour holds most pixels', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 100],
        [pack(50, 0, 0), 1],
      ]),
      1 + 0,
    );
    expect(palette).toHaveLength(1);
    const two = buildPalette(
      histogram([
        [pack(0, 0, 0), 100],
        [pack(50, 0, 0), 1],
        [pack(60, 0, 0), 1],
      ]),
      2,
    );
    expect(two).toEqual([pack(0, 0, 0), pack(55, 0, 0)]);
  });

  it('keeps one colour on each side of a cut when the last colour holds most pixels', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 1],
        [pack(10, 0, 0), 1],
        [pack(20, 0, 0), 100],
      ]),
      2,
    );
    expect(palette).toEqual([pack(5, 0, 0), pack(20, 0, 0)]);
  });

  it('cuts the widest box first, and the first of two equally wide boxes', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 2],
        [pack(40, 0, 0), 2],
        [pack(200, 0, 0), 1],
        [pack(210, 0, 0), 1],
        [pack(250, 0, 0), 1],
      ]),
      3,
    );
    // First cut: {0,40} | {200,210,250}; the right box is wider (50 against 40) and is cut next.
    expect(palette).toEqual([pack(20, 0, 0), pack(205, 0, 0), pack(250, 0, 0)]);
    const equal = buildPalette(
      histogram([
        [pack(0, 0, 0), 1],
        [pack(10, 0, 0), 1],
        [pack(100, 0, 0), 1],
        [pack(110, 0, 0), 1],
      ]),
      3,
    );
    expect(equal).toEqual([pack(0, 0, 0), pack(10, 0, 0), pack(105, 0, 0)]);
  });

  it('never cuts a box of one colour: the palette may be shorter than the limit only when colours ran out', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 5],
        [pack(0, 0, 1), 1],
        [pack(0, 0, 2), 1],
      ]),
      3,
    );
    expect(palette).toEqual([pack(0, 0, 0), pack(0, 0, 1), pack(0, 0, 2)]);
  });

  it('weighs each colour of an average by how often it occurs, in all three channels', () => {
    expect(
      buildPalette(
        histogram([
          [pack(40, 100, 60), 2],
          [pack(0, 0, 0), 2],
        ]),
        1,
      ),
    ).toEqual([pack(20, 50, 30)]);
    expect(
      buildPalette(
        histogram([
          [pack(30, 20, 10), 3],
          [pack(0, 0, 0), 1],
        ]),
        1,
      ),
    ).toEqual([pack(23, 15, 8)]);
  });

  it('compares how far apart the colours are, not how large their values are', () => {
    // Red is 10 apart at a high level, green is 50 apart at a low one: the cut goes along green.
    const palette = buildPalette(
      histogram([
        [pack(100, 0, 0), 1],
        [pack(100, 50, 0), 1],
        [pack(110, 0, 0), 1],
        [pack(110, 50, 0), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(105, 0, 0), pack(105, 50, 0)]);
  });

  it('cuts boxes whose colours are only one step apart', () => {
    const palette = buildPalette(
      histogram([
        [pack(0, 0, 0), 1],
        [pack(0, 0, 1), 1],
        [pack(0, 1, 0), 1],
      ]),
      2,
    );
    expect(palette).toEqual([pack(0, 0, 1), pack(0, 1, 0)]);
  });

  it('puts colours that are equal in the cut channel in the order of their numbers, also inside a box that was cut before', () => {
    // Found by comparing against a version that left ties in the order they came: here the order decides who shares a box.
    const palette = buildPalette(
      histogram([
        [pack(3, 3, 2), 2],
        [pack(3, 1, 3), 1],
        [pack(2, 0, 0), 2],
        [pack(1, 2, 3), 3],
      ]),
      3,
    );
    expect(palette).toEqual([pack(1, 1, 2), pack(3, 1, 3), pack(3, 3, 2)]);
  });

  it('is the same for the same colours however the histogram was filled', () => {
    const entries: [number, number][] = [];
    for (let n = 0; n < 40; n += 1) {
      entries.push([pack((n * 37) % 256, (n * 91) % 256, (n * 13) % 256), (n % 5) + 1]);
    }
    const first = buildPalette(histogram(entries), 6);
    const second = buildPalette(histogram(entries.toReversed()), 6);
    expect(second).toEqual(first);
    expect(first).toHaveLength(6);
    expect(first).toEqual(first.toSorted((a, b) => a - b));
  });
});

describe('nearest', () => {
  const palette = [pack(0, 0, 0), pack(255, 255, 255), pack(255, 0, 0)];

  it('finds the closest colour by the distance of all three channels', () => {
    expect(nearest(palette, 0, 0, 0)).toBe(0);
    expect(nearest(palette, 250, 250, 250)).toBe(1);
    expect(nearest(palette, 250, 10, 10)).toBe(2);
    expect(nearest(palette, 10, 10, 250)).toBe(0);
    expect(nearest(palette, 10, 250, 10)).toBe(0);
    expect(nearest(palette, 128, 128, 128)).toBe(1);
    expect(nearest(palette, 127, 127, 127)).toBe(0);
  });

  it('takes the first of two equally close colours', () => {
    expect(nearest([pack(0, 0, 0), pack(10, 0, 0)], 5, 0, 0)).toBe(0);
    expect(nearest([pack(10, 0, 0), pack(0, 0, 0)], 5, 0, 0)).toBe(0);
  });

  it('returns the first index for an empty palette', () => {
    expect(nearest([], 1, 2, 3)).toBe(0);
  });
});
