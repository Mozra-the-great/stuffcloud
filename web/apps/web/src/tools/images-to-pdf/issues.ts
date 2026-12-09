import { i18n } from '../../i18n/index.ts';
import { t, type MessageKey } from '../../i18n/tools/images-to-pdf.ts';
import { formatBytes } from '../../pdf/format.ts';
import { MAX_DECODED_PIXELS, MAX_IMAGE_BYTES, MAX_JPEG_PIXELS } from './limits.ts';
import type { ImageIssue } from './types.ts';

const KEYS: Readonly<Record<ImageIssue, MessageKey>> = {
  unsupported: 'img2pdf.issue.unsupported',
  'too-many-pixels': 'img2pdf.issue.tooManyPixels',
  'too-large': 'img2pdf.issue.tooLarge',
  'out-of-memory': 'img2pdf.issue.memory',
  failed: 'img2pdf.issue.failed',
};

/** The sentence that tells the visitor why `name` cannot be used. */
export function imageIssueText(issue: ImageIssue, name: string): string {
  return t(KEYS[issue], {
    name,
    max: MAX_DECODED_PIXELS / 1_000_000,
    jpeg: MAX_JPEG_PIXELS / 1_000_000,
    size: formatBytes(MAX_IMAGE_BYTES, i18n.locale),
  });
}
