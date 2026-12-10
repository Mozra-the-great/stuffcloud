import { IMAGE_EXTENSION } from '../../images/names.ts';
import { baseName } from '../../pdf/names.ts';

/** `photo.jpg` with its background removed is `photo_cutout.png`: a PNG, because only PNG keeps the transparency of every browser. */
export function cutoutName(fileName: string): string {
  return `${baseName(fileName, IMAGE_EXTENSION)}_cutout.png`;
}
