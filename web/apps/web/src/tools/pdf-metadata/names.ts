import { baseName } from '../../pdf/names.ts';

/** `report_edited.pdf` for a file `report.pdf` whose metadata was changed. */
export function editedName(fileName: string): string {
  return `${baseName(fileName)}_edited.pdf`;
}

/** `report_clean.pdf` for a file `report.pdf` without its metadata. */
export function cleanName(fileName: string): string {
  return `${baseName(fileName)}_clean.pdf`;
}
