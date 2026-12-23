import { valueAt, type Raster } from '../src/images/raster.ts';

/** Deterministic pseudo-random numbers (mulberry32), so a failing property run can be repeated. */
export function random(seed: number): () => number {
  let state = seed >>> 0;
  return (): number => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** A whole number from `low` to `high`, both included. */
export function whole(next: () => number, low: number, high: number): number {
  return low + Math.floor(next() * (high - low + 1));
}

/** The pixel at (`x`, `y`) as four numbers. */
export function pixelAt(raster: Raster, x: number, y: number): [number, number, number, number] {
  const at = (y * raster.width + x) * 4;
  return [
    valueAt(raster.data, at),
    valueAt(raster.data, at + 1),
    valueAt(raster.data, at + 2),
    valueAt(raster.data, at + 3),
  ];
}

/** A picture of `width` x `height` whose pixel at (x, y) is `pixel(x, y)`. */
export function rasterOf(
  width: number,
  height: number,
  pixel: (x: number, y: number) => readonly [number, number, number, number],
): Raster {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      data.set(pixel(x, y), (y * width + x) * 4);
    }
  }
  return { width, height, data };
}

/** A picture in which no two pixels are equal (the pixel number is written into its colours): any move of a pixel shows. */
export function numbered(width: number, height: number): Raster {
  return rasterOf(width, height, (x, y) => {
    const n = y * width + x;
    return [n & 255, (n >> 8) & 255, 255 - (n & 255), 255];
  });
}

/** A picture of `width` x `height` of one colour. */
export function flat(
  width: number,
  height: number,
  color: readonly [number, number, number, number],
): Raster {
  // In one go: a pixel at a time takes a second for a large picture.
  const data = new Uint8ClampedArray(width * height * 4);
  const [pixel = 0] = new Uint32Array(Uint8ClampedArray.from(color).buffer);
  new Uint32Array(data.buffer).fill(pixel);
  return { width, height, data };
}

/** Noise, from `next`; with `transparent` the opacity is noise as well. */
export function noise(
  next: () => number,
  width: number,
  height: number,
  transparent = false,
): Raster {
  return rasterOf(width, height, () => [
    whole(next, 0, 255),
    whole(next, 0, 255),
    whole(next, 0, 255),
    transparent ? whole(next, 0, 255) : 255,
  ]);
}

/** Every pixel of `raster` as rows of text, to compare two pictures with a readable failure. */
export function rows(raster: Raster): string[] {
  const lines: string[] = [];
  for (let y = 0; y < raster.height; y += 1) {
    const cells: string[] = [];
    for (let x = 0; x < raster.width; x += 1) {
      cells.push(pixelAt(raster, x, y).join(','));
    }
    lines.push(cells.join(' '));
  }
  return lines;
}

/** The item at `at` of a list the test knows is long enough. */
export function item<T>(list: readonly T[], at: number): T {
  const found = list[at];
  if (found === undefined) {
    throw new Error(`no item ${String(at)}`);
  }
  return found;
}
