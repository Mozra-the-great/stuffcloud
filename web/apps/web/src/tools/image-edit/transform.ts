import { clampRect, type SelectionRect } from '@mozra-the-great/kern';
import { createRaster, valueAt, type Raster } from '../../images/raster.ts';
import { isUnchanged, orientedSize, sourcePoint, type Orientation } from './geometry.ts';

/** The 32-bit words of a raster: one word is one pixel, so a pixel is moved with one read and one write. */
function pixels(raster: Raster): Uint32Array {
  return new Uint32Array(raster.data.buffer, raster.data.byteOffset, raster.width * raster.height);
}

/**
 * The part `rect` of the picture as it is put on screen with `orientation`, made in one pass: the
 * pixels are read from where the turn and the mirror say they are and written in the order of the
 * result, so a turned and cropped picture is never made in full first. `rect` is in the
 * coordinates of the turned picture and is cut back to it. Nothing is changed or copied when there
 * is nothing to do (no turn, no mirror, the whole picture): the answer is `source` itself.
 */
export function transformRaster(
  source: Raster,
  orientation: Orientation,
  rect: SelectionRect,
): Raster {
  const frame = orientedSize(orientation, source.width, source.height);
  const crop = clampRect(rect, frame.width, frame.height);
  const whole = crop.width === frame.width && crop.height === frame.height;
  if (whole && isUnchanged(orientation)) {
    return source;
  }
  const result = createRaster(crop.width, crop.height);
  // Where the pixel (x, y) of the result comes from is a straight line in both x and y (a turn
  // and a mirror only swap axes and reverse them), so three points give all of it: the corner and
  // the step to the right and downwards, in pixels of the source.
  const { width, height } = source;
  const start = sourcePoint(orientation, width, height, crop.x, crop.y);
  const right = sourcePoint(orientation, width, height, crop.x + 1, crop.y);
  const down = sourcePoint(orientation, width, height, crop.x, crop.y + 1);
  const step = (right.y - start.y) * width + (right.x - start.x);
  const rowStep = (down.y - start.y) * width + (down.x - start.x);
  const from = pixels(source);
  const to = pixels(result);
  let rowStart = start.y * width + start.x;
  // Stryker disable next-line EqualityOperator: a row past the last one writes past the end of the array, which a typed array drops.
  for (let y = 0; y < crop.height; y += 1) {
    let at = rowStart;
    const out = y * crop.width;
    // Stryker disable next-line EqualityOperator: the extra pixel lands where the next row starts (or past the end), and the next row writes over it.
    for (let x = 0; x < crop.width; x += 1) {
      to[out + x] = valueAt(from, at);
      at += step;
    }
    rowStart += rowStep;
  }
  return result;
}
