import { FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
import { IMAGE_EXTENSION } from '../../images/names.ts';
import { baseName } from '../../pdf/names.ts';

/** `photo.png` edited and saved as a JPEG is `photo_edited.jpg`. */
export function editedName(fileName: string, format: OutputFormat): string {
  return `${baseName(fileName, IMAGE_EXTENSION)}_edited.${FORMAT_INFO[format].extension}`;
}

/** The name of the ZIP of several results. */
export const ZIP_NAME = 'images_edited.zip';
