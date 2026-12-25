import { i18n } from '../i18n/index.ts';

const UNITS: readonly (readonly [size: number, unit: string])[] = [
  [1_000_000_000_000, 'terabyte'],
  [1_000_000_000, 'gigabyte'],
  [1_000_000, 'megabyte'],
  [1_000, 'kilobyte'],
];

/**
 * An amount of storage for people ("1.4 MB"), with 1000 as the step: the limits of hosting are said in megabytes of a
 * million bytes, so 5,000 MB read as 5 GB.
 */
export function amountText(bytes: number): string {
  const [size, unit] = UNITS.find(([least]) => bytes >= least) ?? [1, 'byte'];
  return i18n.number(bytes / size, {
    style: 'unit',
    unit,
    maximumFractionDigits: 1,
  });
}
