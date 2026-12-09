import { FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
import { baseName } from '../../pdf/names.ts';

/** The extension of an image file: what follows the last dot, up to five characters. */
const EXTENSION = /\.[^./\\]{1,5}$/;

/** `photo.png` edited and saved as a JPEG is `photo_edited.jpg`. */
export function editedName(fileName: string, format: OutputFormat): string {
  return `${baseName(fileName, EXTENSION)}_edited.${FORMAT_INFO[format].extension}`;
}

/** Makes every name unique by numbering repeats (`a.png`, `a-2.png`, `a-3.png`), case-insensitively. */
export function uniqueNames(names: readonly string[]): string[] {
  const seen = new Set<string>();
  return names.map((name) => {
    const dot = name.lastIndexOf('.');
    const stem = dot < 0 ? name : name.slice(0, dot);
    const extension = dot < 0 ? '' : name.slice(dot);
    let candidate = name;
    for (let n = 2; seen.has(candidate.toLowerCase()); n += 1) {
      candidate = `${stem}-${String(n)}${extension}`;
    }
    seen.add(candidate.toLowerCase());
    return candidate;
  });
}

/** The name of the ZIP of several results. */
export const ZIP_NAME = 'images_edited.zip';
