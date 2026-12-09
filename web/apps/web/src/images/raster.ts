/**
 * A picture as pixels the code can compute with: 8-bit RGBA, rows top to bottom, colours not
 * premultiplied (what `getImageData` gives and `putImageData` takes). Everything that changes
 * pixels (turning, cropping, resizing) is a pure function on a `Raster`, so it is exactly the same
 * in every browser and testable without one. Decoding and encoding are the browser's job
 * (`codec.ts`); a codec of another kind (WASM, issue #20) only has to produce and read a `Raster`.
 */
export interface Raster {
  readonly width: number;
  readonly height: number;
  /** `width * height * 4` bytes: red, green, blue, opacity of each pixel. */
  readonly data: Uint8ClampedArray<ArrayBuffer>;
}

/** A transparent black picture. */
export function createRaster(width: number, height: number): Raster {
  return { width, height, data: new Uint8ClampedArray(width * height * 4) };
}

/** Whether any pixel is not fully opaque. */
export function hasTransparency(raster: Raster): boolean {
  const { data } = raster;
  // Stryker disable next-line EqualityOperator: the length is a multiple of 4 and `at` starts at 3, so it is never equal to the length.
  for (let at = 3; at < data.length; at += 4) {
    if (data[at] !== 255) {
      return true;
    }
  }
  return false;
}

/**
 * Lays the picture on white, in place, and makes every pixel opaque: what a format without
 * transparency (JPEG) shows of a picture with some. Left to the encoder, the transparent parts of a
 * PNG would come out black.
 */
export function flattenOntoWhite(raster: Raster): Raster {
  const { data } = raster;
  // Stryker disable next-line EqualityOperator: a turn with `at` equal to the length only writes past the end of the array, which a typed array drops.
  for (let at = 0; at < data.length; at += 4) {
    const alpha = valueAt(data, at + 3);
    // An opaque pixel comes out as it is: `rest` is 0 and `(c * 255) / 255` is exactly `c`.
    const rest = 255 * (255 - alpha);
    data[at] = (valueAt(data, at) * alpha + rest) / 255;
    data[at + 1] = (valueAt(data, at + 1) * alpha + rest) / 255;
    data[at + 2] = (valueAt(data, at + 2) * alpha + rest) / 255;
    data[at + 3] = 255;
  }
  return raster;
}

/**
 * `values[at]` as a number. A read from an array is `number | undefined` for the compiler (the
 * index might be past the end); the loops that use this stay inside, so the `0` is never read.
 */
export function valueAt(values: ArrayLike<number>, at: number): number {
  return values[at] ?? 0;
}
