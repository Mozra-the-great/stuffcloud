import { IMAGE_EXTENSION } from '../../images/names.ts';
import { baseName } from '../../pdf/names.ts';

/** `photo.jpg` made into pixel art is `photo_pixel.png`: a PNG, so it never equals the name of the original. */
export function pixelName(fileName: string): string {
  return `${baseName(fileName, IMAGE_EXTENSION)}_pixel.png`;
}
