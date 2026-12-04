import { baseName } from '../../pdf/names.ts';

/** The extension of an image file: what follows the last dot, up to five characters. */
const EXTENSION = /\.[^./\\]{1,5}$/;

/**
 * The name of the PDF made of the images `fileNames`: the name of the image when there is one,
 * `images.pdf` otherwise.
 */
export function pdfName(fileNames: readonly string[]): string {
  const [only, ...others] = fileNames;
  return only !== undefined && others.length === 0
    ? `${baseName(only, EXTENSION)}.pdf`
    : 'images.pdf';
}
