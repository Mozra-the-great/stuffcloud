import { centredRatioRect, clampRect, wholeRect, type SelectionRect } from '@mozra-the-great/kern';
import { fitsPixels } from '../../images/limits.ts';
import { orientedSize } from './geometry.ts';
import type { CropSetting, EditSettings, ResizeSetting } from './types.ts';

/** The part of a `width` x `height` picture (as it is shown) that `crop` keeps. */
export function resolveCrop(crop: CropSetting, width: number, height: number): SelectionRect {
  // Not a case of the switch: kern's `centredRatioRect` answers the whole picture for a missing ratio, so a
  // `none` that fell through to `ratio` would be the same, and no test could tell the two ways apart.
  if (crop.kind === 'none') {
    return wholeRect(width, height);
  }
  return crop.kind === 'ratio'
    ? centredRatioRect(width, height, crop.ratio)
    : clampRect(crop.rect, width, height);
}

/**
 * The size of the result for a picture of `width` x `height` pixels: the sides the visitor gave, a
 * share of the picture, or the picture itself. With the proportions kept the picture is scaled to
 * fit the given sides (one side given: that one decides); without, a side that is not given stays.
 */
export function resolveSize(
  resize: ResizeSetting,
  width: number,
  height: number,
): { readonly width: number; readonly height: number } {
  if (resize.mode === 'none') {
    return { width, height };
  }
  if (resize.mode === 'percent') {
    return {
      width: Math.max(1, Math.round((width * resize.percent) / 100)),
      height: Math.max(1, Math.round((height * resize.percent) / 100)),
    };
  }
  if (!resize.lock) {
    return { width: resize.width ?? width, height: resize.height ?? height };
  }
  const scales = [
    resize.width === null ? Infinity : resize.width / width,
    resize.height === null ? Infinity : resize.height / height,
  ];
  const scale = Math.min(...scales);
  return scale === Infinity
    ? { width, height }
    : {
        width: Math.max(1, Math.round(width * scale)),
        height: Math.max(1, Math.round(height * scale)),
      };
}

/** The size of the result for a stored picture of `width` x `height` pixels: turned, cropped, resized. */
export function resultSize(
  settings: Pick<EditSettings, 'orientation' | 'crop' | 'resize'>,
  width: number,
  height: number,
): { readonly width: number; readonly height: number } {
  const shown = orientedSize(settings.orientation, width, height);
  const kept = resolveCrop(settings.crop, shown.width, shown.height);
  return resolveSize(settings.resize, kept.width, kept.height);
}

/**
 * The pixels an edit of a `width` x `height` picture holds at its largest: the picture as decoded or
 * the result, whichever has more. What the gate weighs the edit by (`gate.ts`): memory follows pixels.
 */
export function editPixels(
  settings: Pick<EditSettings, 'orientation' | 'crop' | 'resize'>,
  width: number,
  height: number,
): number {
  const size = resultSize(settings, width, height);
  return Math.max(width * height, size.width * size.height);
}

/** Whether the result of a picture of this size is within the memory guard. */
export function fitsResult(size: { readonly width: number; readonly height: number }): boolean {
  return fitsPixels(size.width, size.height);
}

/** Whether `resize` says what to do: a number of pixels needs at least one side. */
export function isResizeReady(resize: ResizeSetting): boolean {
  return resize.mode !== 'pixels' || resize.width !== null || resize.height !== null;
}
