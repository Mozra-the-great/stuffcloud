import { hasTransparency, valueAt, type Raster } from '../../images/raster.ts';
import { resizeRaster } from '../../images/resample.ts';
import {
  MODEL_MEAN,
  MODEL_SIDE,
  MODEL_SPREAD,
  SHARP_CENTRE,
  SHARP_STEEPNESS,
  type Edges,
} from './limits.ts';

/**
 * The picture side of the background remover (ADR 0024), in pure code: what goes into the model, what
 * comes out of it, and how the matte (how much of each place belongs to the subject, 0 to 1) is laid
 * over the picture. The model itself is in `segmenter.ts`.
 */

/**
 * The input of the model for `raster`: the picture stretched to the square the model takes, laid on
 * white where it is transparent, scaled so that the brightest value of the picture is 1 and then
 * normalised per channel with the model's mean and spread, as planes of red, green and blue (1 x 3 x
 * side x side). This is what the model was trained with (the preparation of the U²-Net authors).
 */
export function modelInput(raster: Raster): Float32Array {
  const side = MODEL_SIDE;
  const small = resizeRaster(raster, side, side);
  const data = hasTransparency(small) ? flatOnWhite(small.data) : small.data;
  let brightest = 0;
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === data.length` reads zeros past the end, which cannot be the brightest value.
  for (let at = 0; at < data.length; at += 4) {
    brightest = Math.max(
      brightest,
      valueAt(data, at),
      valueAt(data, at + 1),
      valueAt(data, at + 2),
    );
  }
  // A picture that is all black has nothing to scale by.
  const scale = brightest === 0 ? 1 : brightest;
  const input = new Float32Array(3 * side * side);
  for (let pixel = 0; pixel < side * side; pixel += 1) {
    // Stryker disable next-line EqualityOperator: with `<=` the pass at `channel === 3` writes past the end of the input (the plane after the blue one does not exist), which a typed array drops.
    for (let channel = 0; channel < 3; channel += 1) {
      input[channel * side * side + pixel] =
        (valueAt(data, pixel * 4 + channel) / scale - valueAt(MODEL_MEAN, channel)) /
        valueAt(MODEL_SPREAD, channel);
    }
  }
  return input;
}

/** The colours of `data` laid on white by their opacity (a copy; `data` is not changed). */
function flatOnWhite(data: Uint8ClampedArray): Uint8ClampedArray {
  const out = new Uint8ClampedArray(data.length);
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === data.length` writes past the end of the copy, which a typed array drops.
  for (let at = 0; at < data.length; at += 4) {
    const alpha = valueAt(data, at + 3);
    // Stryker disable next-line EqualityOperator: with `<=` the pass at `channel === 3` writes the opacity, which the line after the loop sets to 255 anyway.
    for (let channel = 0; channel < 3; channel += 1) {
      out[at + channel] = (valueAt(data, at + channel) * alpha + 255 * (255 - alpha)) / 255;
    }
    out[at + 3] = 255;
  }
  return out;
}

/** The matte the model made, stretched so that its least value is 0 and its greatest is 1 (all 0 when it is flat). */
export function normaliseMatte(output: Float32Array): Float32Array {
  let low = Infinity;
  let high = -Infinity;
  for (const value of output) {
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  const range = high - low;
  return output.map((value) => (range > 0 ? (value - low) / range : 0));
}

/** For every pixel of an axis of `size` pixels: the two matte cells it lies between and the weight of the second. */
function axis(size: number): { first: Int32Array; second: Int32Array; weight: Float64Array } {
  const first = new Int32Array(size);
  const second = new Int32Array(size);
  const weight = new Float64Array(size);
  const last = MODEL_SIDE - 1;
  // Stryker disable next-line EqualityOperator: with `<=` the pass at `at === size` writes past the end of the three lists, which a typed array drops.
  for (let at = 0; at < size; at += 1) {
    // The centre of the pixel, in cells of the matte (a cell sits at its middle).
    const place = Math.min(last, Math.max(0, ((at + 0.5) * MODEL_SIDE) / size - 0.5));
    const low = Math.floor(place);
    first[at] = low;
    second[at] = Math.min(last, low + 1);
    weight[at] = place - low;
  }
  return { first, second, weight };
}

/**
 * Makes everything of `raster` that is not the subject transparent, in place: the opacity of each
 * pixel is multiplied by the matte, which is stretched over the picture with bilinear smoothing. With
 * sharp edges the matte is first cut at its middle with a slope one pixel wide, so the outline is
 * clean but not jagged.
 */
export function cutOut(raster: Raster, matte: Float32Array, edges: Edges): Raster {
  const { width, height, data } = raster;
  const columns = axis(width);
  const rows = axis(height);
  // A large picture stretches a cell of the matte over several pixels: the slope of the sharp edge is steep enough to be about a pixel wide.
  const steepness = Math.max(SHARP_STEEPNESS, Math.max(width, height) / MODEL_SIDE);
  const cell = (x: number, y: number): number => valueAt(matte, y * MODEL_SIDE + x);
  // Stryker disable next-line EqualityOperator: with `<=` the row at `y === height` is past the end of the picture: every write lands past the end of its data, which a typed array drops.
  for (let y = 0; y < height; y += 1) {
    const top = valueAt(rows.first, y);
    const bottom = valueAt(rows.second, y);
    const wy = valueAt(rows.weight, y);
    for (let x = 0; x < width; x += 1) {
      const left = valueAt(columns.first, x);
      const right = valueAt(columns.second, x);
      const wx = valueAt(columns.weight, x);
      const upper = cell(left, top) * (1 - wx) + cell(right, top) * wx;
      const lower = cell(left, bottom) * (1 - wx) + cell(right, bottom) * wx;
      let share = upper * (1 - wy) + lower * wy;
      if (edges === 'sharp') {
        share = Math.min(1, Math.max(0, (share - SHARP_CENTRE) * steepness + SHARP_CENTRE));
      }
      const at = (y * width + x) * 4 + 3;
      data[at] = valueAt(data, at) * share;
    }
  }
  return raster;
}
