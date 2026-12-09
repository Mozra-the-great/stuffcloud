import { wholeRect, type SelectionRect } from '@mozra-the-great/kern';
import { describe, expect, it } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import {
  flip,
  orientedSize,
  rotate,
  UNCHANGED,
  type Orientation,
  type Turns,
} from '../../src/tools/image-edit/geometry.ts';
import { transformRaster } from '../../src/tools/image-edit/transform.ts';
import { item, numbered, pixelAt, random, rasterOf, rows, whole } from '../raster-helpers.ts';

// The reference: the three things a visitor can do, written the obvious way, one pixel at a time.
function turnRight(source: Raster): Raster {
  return rasterOf(source.height, source.width, (x, y) => pixelAt(source, y, source.height - 1 - x));
}

function mirror(source: Raster): Raster {
  return rasterOf(source.width, source.height, (x, y) => pixelAt(source, source.width - 1 - x, y));
}

function cut(source: Raster, rect: SelectionRect): Raster {
  return rasterOf(rect.width, rect.height, (x, y) => pixelAt(source, rect.x + x, rect.y + y));
}

/** The picture as `orientation` says: mirrored first, then turned clockwise. */
function reference(source: Raster, orientation: Orientation): Raster {
  let result = orientation.mirrored ? mirror(source) : source;
  for (let n = 0; n < orientation.turns; n += 1) {
    result = turnRight(result);
  }
  return result;
}

const every: Orientation[] = [0, 1, 2, 3].flatMap((turns) =>
  [false, true].map((mirrored) => ({ turns: turns as Turns, mirrored })),
);

describe('transformRaster', () => {
  it('gives the picture itself when there is nothing to do', () => {
    const source = numbered(4, 3);
    expect(transformRaster(source, UNCHANGED, wholeRect(4, 3))).toBe(source);
    // A rectangle larger than the picture is cut back to it.
    expect(transformRaster(source, UNCHANGED, { x: -5, y: -5, width: 100, height: 100 })).toBe(
      source,
    );
  });

  it('makes a copy as soon as one pixel is cropped away, one side at a time', () => {
    const source = numbered(4, 3);
    for (const rect of [
      { x: 1, y: 0, width: 3, height: 3 },
      { x: 0, y: 0, width: 3, height: 3 },
      { x: 0, y: 1, width: 4, height: 2 },
      { x: 0, y: 0, width: 4, height: 2 },
    ]) {
      const result = transformRaster(source, UNCHANGED, rect);
      expect(result).not.toBe(source);
      expect(rows(result)).toEqual(rows(cut(source, rect)));
    }
  });

  it('turns a 3 x 2 picture in each of the eight ways', () => {
    const source = rasterOf(3, 2, (x, y) => [x * 10, y * 10, 0, 255]);
    expect(rows(transformRaster(source, { turns: 1, mirrored: false }, wholeRect(2, 3)))).toEqual([
      '0,10,0,255 0,0,0,255',
      '10,10,0,255 10,0,0,255',
      '20,10,0,255 20,0,0,255',
    ]);
    expect(rows(transformRaster(source, { turns: 0, mirrored: true }, wholeRect(3, 2)))).toEqual([
      '20,0,0,255 10,0,0,255 0,0,0,255',
      '20,10,0,255 10,10,0,255 0,10,0,255',
    ]);
    expect(rows(transformRaster(source, { turns: 2, mirrored: true }, wholeRect(3, 2)))).toEqual([
      '0,10,0,255 10,10,0,255 20,10,0,255',
      '0,0,0,255 10,0,0,255 20,0,0,255',
    ]);
  });

  it('does what the obvious way does, for every orientation and every crop (seeded random pictures)', () => {
    const next = random(21);
    for (let n = 0; n < 400; n += 1) {
      const source = numbered(whole(next, 1, 9), whole(next, 1, 9));
      const orientation = item(every, whole(next, 0, 7));
      const shown = orientedSize(orientation, source.width, source.height);
      const rect = {
        x: whole(next, 0, shown.width - 1),
        y: whole(next, 0, shown.height - 1),
        width: 0,
        height: 0,
      };
      const crop: SelectionRect = {
        ...rect,
        width: whole(next, 1, shown.width - rect.x),
        height: whole(next, 1, shown.height - rect.y),
      };
      const result = transformRaster(source, orientation, crop);
      expect(rows(result), JSON.stringify({ orientation, crop })).toEqual(
        rows(cut(reference(source, orientation), crop)),
      );
    }
  });

  it('turns and crops in one pass: the crop is in the coordinates of the turned picture', () => {
    const source = rasterOf(4, 2, (x, y) => [x, y, 0, 255]);
    // Turned a quarter clockwise the picture is 2 wide and 4 high; its second row, left pixel, is the source's (1, 1).
    const result = transformRaster(
      source,
      { turns: 1, mirrored: false },
      { x: 0, y: 1, width: 2, height: 2 },
    );
    expect(rows(result)).toEqual(['1,1,0,255 1,0,0,255', '2,1,0,255 2,0,0,255']);
  });

  it('cuts a rectangle that reaches past the picture back to it', () => {
    const source = numbered(4, 3);
    const turned: Orientation = { turns: 1, mirrored: false };
    // The turned picture is 3 x 4: a rectangle of 50 x 50 at (1, 1) becomes all of it.
    const entire = transformRaster(source, turned, { x: 1, y: 1, width: 50, height: 50 });
    expect(rows(entire)).toEqual(rows(reference(source, turned)));
    // One that starts outside is pulled back in and keeps its size.
    const moved = transformRaster(source, turned, { x: 9, y: 9, width: 2, height: 2 });
    expect(rows(moved)).toEqual(
      rows(cut(reference(source, turned), { x: 1, y: 2, width: 2, height: 2 })),
    );
  });

  it('keeps every colour channel and the opacity of a pixel', () => {
    const source = rasterOf(2, 1, (x) => (x === 0 ? [1, 2, 3, 4] : [250, 251, 252, 253]));
    const result = transformRaster(source, { turns: 0, mirrored: true }, wholeRect(2, 1));
    expect(rows(result)).toEqual(['250,251,252,253 1,2,3,4']);
  });

  it('is undone by turning back: four quarter turns of a crop-free picture are the picture (seeded random pictures)', () => {
    const next = random(22);
    for (let n = 0; n < 100; n += 1) {
      const source = numbered(whole(next, 1, 12), whole(next, 1, 12));
      let state: Orientation = UNCHANGED;
      let picture = source;
      for (let turn = 0; turn < 4; turn += 1) {
        state = rotate(state, 'clockwise');
        const shown = orientedSize(state, source.width, source.height);
        picture = transformRaster(
          picture,
          rotate(UNCHANGED, 'clockwise'),
          wholeRect(shown.width, shown.height),
        );
      }
      expect(rows(picture)).toEqual(rows(source));
    }
  });

  it('follows the group: a flip after a turn is the picture turned and then flipped (seeded random operations)', () => {
    const next = random(23);
    for (let n = 0; n < 200; n += 1) {
      const source = numbered(whole(next, 1, 8), whole(next, 1, 8));
      let orientation: Orientation = UNCHANGED;
      let picture = source;
      for (let step = 0; step < whole(next, 1, 8); step += 1) {
        const choice = whole(next, 0, 3);
        orientation =
          choice === 0
            ? rotate(orientation, 'clockwise')
            : choice === 1
              ? rotate(orientation, 'anticlockwise')
              : choice === 2
                ? flip(orientation, 'horizontal')
                : flip(orientation, 'vertical');
        // The same step done to the picture itself, with the other tools of the reference.
        picture =
          choice === 0
            ? turnRight(picture)
            : choice === 1
              ? turnRight(turnRight(turnRight(picture)))
              : choice === 2
                ? mirror(picture)
                : mirror(turnRight(turnRight(picture)));
      }
      const shown = orientedSize(orientation, source.width, source.height);
      expect(
        rows(transformRaster(source, orientation, wholeRect(shown.width, shown.height))),
      ).toEqual(rows(picture));
    }
  });
});
