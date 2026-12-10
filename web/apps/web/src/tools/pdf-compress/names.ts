import { baseName } from '../../pdf/names.ts';

/** `report_compressed.pdf` for a file `report.pdf`. */
export function compressedName(fileName: string): string {
  return `${baseName(fileName)}_compressed.pdf`;
}
