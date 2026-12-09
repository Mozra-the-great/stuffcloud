import { IMAGE_EXTENSION } from '../../images/names.ts';
import { baseName } from '../../pdf/names.ts';
import { CONVERT_FORMAT_INFO, type ConvertFormat, type InputFormat } from './formats.ts';

/**
 * `photo.png` saved as a JPEG is `photo_converted.jpg`; saved as a PNG again (smaller) it is
 * `photo_compressed.png`: the name says what happened, and never equals the name of the original.
 */
export function convertedName(
  fileName: string,
  from: InputFormat,
  to: ConvertFormat,
): string {
  const word = from === to ? 'compressed' : 'converted';
  return `${baseName(fileName, IMAGE_EXTENSION)}_${word}.${CONVERT_FORMAT_INFO[to].extension}`;
}

/** The name of the ZIP of several results. */
export const ZIP_NAME = 'images_converted.zip';
