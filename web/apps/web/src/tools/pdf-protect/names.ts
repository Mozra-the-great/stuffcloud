import { baseName } from '../../pdf/names.ts';

/** `report_protected.pdf` for a file `report.pdf` that got a password. */
export function protectedName(fileName: string): string {
  return `${baseName(fileName)}_protected.pdf`;
}

/** `report_unlocked.pdf` for a file `report.pdf` whose password was removed. */
export function unlockedName(fileName: string): string {
  return `${baseName(fileName)}_unlocked.pdf`;
}
