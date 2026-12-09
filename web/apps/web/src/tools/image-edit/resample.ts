import { createRaster, hasTransparency, valueAt, type Raster } from '../../images/raster.ts';

/**
 * Resizing a picture, in pure code so that every browser produces the same pixels. Each axis is
 * resampled on its own (a horizontal and a vertical pass): shrinking takes the average of the
 * source pixels the new pixel covers, weighted by how much of each it covers (the area average, no
 * aliasing and exactly a mean); enlarging uses the Catmull-Rom cubic through the four nearest
 * pixels (sharper than linear, passes through every source pixel). Colours are weighted by opacity,
 * so a transparent pixel of any colour never tints its neighbours.
 */

/** For every new pixel along an axis: the source pixels it is made of, and their weights (they add up to 1). */
export interface AxisWeights {
  /** First source pixel of each new pixel. */
  readonly first: Int32Array;
  /** How many source pixels, from `first` on, each new pixel is made of. */
  readonly count: Int32Array;
  /** Where the weights of each new pixel start in `values`. */
  readonly offset: Int32Array;
  readonly values: Float64Array;
}

/** The Catmull-Rom weights of the four pixels around a point `t` (0 to 1) past the second one. */
export function catmullRom(t: number): [number, number, number, number] {
  const t2 = t * t;
  const t3 = t2 * t;
  return [
    (-t3 + 2 * t2 - t) / 2,
    (3 * t3 - 5 * t2 + 2) / 2,
    (-3 * t3 + 4 * t2 + t) / 2,
    (t3 - t2) / 2,
  ];
}

function between(low: number, value: number, high: number): number {
  return Math.min(high, Math.max(low, value));
}

/** The weights to make `target` pixels out of `source` pixels along one axis. */
export function axisWeights(source: number, target: number): AxisWeights {
  const scale = source / target;
  const first = new Int32Array(target);
  const count = new Int32Array(target);
  const offset = new Int32Array(target);
  const lists: number[][] = [];
  let total = 0;
  for (let at = 0; at < target; at += 1) {
    let list: number[];
    if (scale >= 1) {
      // The new pixel covers [at * scale, (at + 1) * scale) of the source.
      const low = at * scale;
      const high = Math.min(source, (at + 1) * scale);
      first[at] = Math.floor(low);
      const last = Math.ceil(high);
      list = [];
      for (let pixel = valueAt(first, at); pixel < last; pixel += 1) {
        list.push(Math.min(pixel + 1, high) - Math.max(pixel, low));
      }
    } else {
      // The centre of the new pixel, in source pixels (a pixel sits at its middle).
      const centre = (at + 0.5) * scale - 0.5;
      const base = Math.floor(centre) - 1;
      const weights = catmullRom(centre - Math.floor(centre));
      // A tap past an edge repeats the edge pixel: its weight goes there. The first tap is never
      // past the last pixel (`centre` is below `source - 0.5`), and the taps are consecutive, so
      // the clamped pixels leave no gap and the list grows to exactly the pixels they reach.
      first[at] = Math.max(0, base);
      list = [];
      for (let tap = 0; tap < 4; tap += 1) {
        const pixel = between(0, base + tap, source - 1) - valueAt(first, at);
        // Stryker disable next-line ArithmeticOperator: with `-` every entry of the list is the negative of what it is now, and the division by the sum, which is negative then too, gives the same weights.
        list[pixel] = valueAt(list, pixel) + valueAt(weights, tap);
      }
    }
    const sum = list.reduce((all, weight) => all + weight, 0);
    count[at] = list.length;
    offset[at] = total;
    total += list.length;
    lists.push(list.map((weight) => weight / sum));
  }
  const values = new Float64Array(total);
  for (const [at, list] of lists.entries()) {
    values.set(list, offset[at]);
  }
  return { first, count, offset, values };
}

/** One pass along the rows: `source` made `target` pixels wide. */
function resizeWidth(source: Raster, target: number, opaque: boolean): Raster {
  const { width, height, data } = source;
  const weights = axisWeights(width, target);
  const result = createRaster(target, height);
  const out = result.data;
  // Stryker disable next-line EqualityOperator: a row past the last one reads zeros and writes past the end of the array, which a typed array drops.
  for (let y = 0; y < height; y += 1) {
    const row = y * width * 4;
    const outRow = y * target * 4;
    // Stryker disable next-line EqualityOperator: the extra turn has no taps and stores a zero pixel where the next row starts (or past the end), and the next row writes over it.
    for (let at = 0; at < target; at += 1) {
      const count = valueAt(weights.count, at);
      let pixel = row + valueAt(weights.first, at) * 4;
      const weightsAt = valueAt(weights.offset, at);
      let red = 0;
      let green = 0;
      let blue = 0;
      let alpha = 0;
      for (let tap = 0; tap < count; tap += 1) {
        const weight = valueAt(weights.values, weightsAt + tap);
        if (opaque) {
          red += weight * valueAt(data, pixel);
          green += weight * valueAt(data, pixel + 1);
          blue += weight * valueAt(data, pixel + 2);
        } else {
          const own = weight * valueAt(data, pixel + 3);
          red += own * valueAt(data, pixel);
          green += own * valueAt(data, pixel + 1);
          blue += own * valueAt(data, pixel + 2);
          alpha += own;
        }
        pixel += 4;
      }
      store(out, outRow + at * 4, red, green, blue, alpha, opaque);
    }
  }
  return result;
}

/** One pass along the columns: `source` made `target` pixels high. */
function resizeHeight(source: Raster, target: number, opaque: boolean): Raster {
  const { width, height, data } = source;
  const weights = axisWeights(height, target);
  const result = createRaster(width, target);
  const out = result.data;
  const stride = width * 4;
  // Stryker disable next-line EqualityOperator: the extra row has no taps and its pixels lie past the end of the array, which a typed array drops.
  for (let at = 0; at < target; at += 1) {
    const count = valueAt(weights.count, at);
    const first = valueAt(weights.first, at) * stride;
    const weightsAt = valueAt(weights.offset, at);
    const outRow = at * stride;
    // Stryker disable next-line EqualityOperator: the extra column stores a zero pixel where the next row starts (or past the end), and the next row writes over it.
    for (let x = 0; x < width; x += 1) {
      let pixel = first + x * 4;
      let red = 0;
      let green = 0;
      let blue = 0;
      let alpha = 0;
      for (let tap = 0; tap < count; tap += 1) {
        const weight = valueAt(weights.values, weightsAt + tap);
        if (opaque) {
          red += weight * valueAt(data, pixel);
          green += weight * valueAt(data, pixel + 1);
          blue += weight * valueAt(data, pixel + 2);
        } else {
          const own = weight * valueAt(data, pixel + 3);
          red += own * valueAt(data, pixel);
          green += own * valueAt(data, pixel + 1);
          blue += own * valueAt(data, pixel + 2);
          alpha += own;
        }
        pixel += stride;
      }
      store(out, outRow + x * 4, red, green, blue, alpha, opaque);
    }
  }
  return result;
}

/**
 * Writes one new pixel. `red`, `green` and `blue` are sums of weight x value (opaque) or of
 * weight x opacity x value; the opacity is the sum of weight x opacity. The array rounds and clamps.
 */
function store(
  out: Uint8ClampedArray,
  at: number,
  red: number,
  green: number,
  blue: number,
  alpha: number,
  opaque: boolean,
): void {
  if (opaque) {
    out[at] = red;
    out[at + 1] = green;
    out[at + 2] = blue;
    out[at + 3] = 255;
    return;
  }
  // Stryker disable next-line EqualityOperator: with an opacity of 0 the colour is `0 / 0`, NaN, which the array stores as 0: the pixel stays transparent black as it is.
  if (alpha > 0) {
    out[at] = red / alpha;
    out[at + 1] = green / alpha;
    out[at + 2] = blue / alpha;
    out[at + 3] = alpha;
  }
}

/**
 * `source` resized to `width` x `height` pixels. The result is a new raster; `source` itself is
 * returned when the size does not change. The pass that leaves the smaller picture in between goes
 * first.
 */
export function resizeRaster(source: Raster, width: number, height: number): Raster {
  if (width === source.width && height === source.height) {
    return source;
  }
  const opaque = !hasTransparency(source);
  const widthFirst = width * source.height <= source.width * height;
  // Stryker disable next-line BlockStatement,ConditionalExpression: the pass over an axis that keeps its size has weights of exactly 1, so running it (the other branches do) changes no pixel; the test only saves the work.
  if (width === source.width) {
    return resizeHeight(source, height, opaque);
  }
  // Stryker disable next-line BlockStatement,ConditionalExpression: the same as above, for the other axis.
  if (height === source.height) {
    return resizeWidth(source, width, opaque);
  }
  return widthFirst
    ? resizeHeight(resizeWidth(source, width, opaque), height, opaque)
    : resizeWidth(resizeHeight(source, height, opaque), width, opaque);
}
