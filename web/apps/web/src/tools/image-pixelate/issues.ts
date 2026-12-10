import { i18n } from '../../i18n/index.ts';
import { t, type MessageKey } from '../../i18n/tools/image-pixelate.ts';
import { MAX_FILE_BYTES, MAX_PIXELS, MAX_SIDE } from '../../images/limits.ts';
import { formatBytes } from '../../pdf/format.ts';
import type { PixelIssue } from './types.ts';

const KEYS: Readonly<Record<PixelIssue, MessageKey>> = {
  unsupported: 'pixel.issue.unsupported',
  'too-large': 'pixel.issue.tooLarge',
  'too-many-pixels': 'pixel.issue.tooManyPixels',
  'output-too-large': 'pixel.issue.outputTooLarge',
  'out-of-memory': 'pixel.issue.memory',
  // A PNG can always be saved; a browser that cannot is told the same as for any other failure of the browser.
  'format-unsupported': 'pixel.issue.failed',
  failed: 'pixel.issue.failed',
};

/** The sentence that tells the visitor why `name` cannot be used or saved. */
export function pixelIssueText(issue: PixelIssue, name: string): string {
  return t(KEYS[issue], {
    name,
    max: MAX_PIXELS / 1_000_000,
    side: MAX_SIDE,
    size: formatBytes(MAX_FILE_BYTES, i18n.locale),
  });
}
