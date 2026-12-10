import { i18n } from '../../i18n/index.ts';
import { t, type MessageKey } from '../../i18n/tools/image-convert.ts';
import { MAX_FILE_BYTES, MAX_OUTPUT_BYTES, MAX_PIXELS, MAX_SIDE } from '../../images/limits.ts';
import { formatBytes } from '../../pdf/format.ts';
import { MAX_AVIF_PIXELS, MAX_OPTIMISE_PIXELS } from './limits.ts';
import type { ConvertIssue } from './types.ts';

/** What can stop one file: what the worker reports, and the limit on all results together (the page knows that one). */
export type FileIssue = ConvertIssue | 'results-too-large';

const KEYS: Readonly<Record<FileIssue, MessageKey>> = {
  unsupported: 'imgconv.issue.unsupported',
  'too-large': 'imgconv.issue.tooLarge',
  'too-many-pixels': 'imgconv.issue.tooManyPixels',
  'avif-too-large': 'imgconv.issue.avifTooLarge',
  'optimise-too-large': 'imgconv.issue.optimiseTooLarge',
  'out-of-memory': 'imgconv.issue.memory',
  'format-unsupported': 'imgconv.issue.format',
  failed: 'imgconv.issue.failed',
  'results-too-large': 'imgconv.issue.resultsTooLarge',
};

/** The limit in pixels that the sentence of an issue names. */
const PIXEL_LIMITS: Readonly<Partial<Record<FileIssue, number>>> = {
  'too-many-pixels': MAX_PIXELS,
  'avif-too-large': MAX_AVIF_PIXELS,
  'optimise-too-large': MAX_OPTIMISE_PIXELS,
};

/** The sentence that tells the visitor why `name` cannot be used or converted. */
export function convertIssueText(issue: FileIssue, name: string): string {
  return t(KEYS[issue], {
    name,
    max: (PIXEL_LIMITS[issue] ?? 0) / 1_000_000,
    side: MAX_SIDE,
    size: formatBytes(
      issue === 'results-too-large' ? MAX_OUTPUT_BYTES : MAX_FILE_BYTES,
      i18n.locale,
    ),
  });
}
