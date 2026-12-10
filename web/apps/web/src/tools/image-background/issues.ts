import { i18n } from '../../i18n/index.ts';
import { t, type MessageKey } from '../../i18n/tools/image-background.ts';
import { MAX_FILE_BYTES, MAX_PIXELS, MAX_SIDE } from '../../images/limits.ts';
import { formatBytes } from '../../pdf/format.ts';
import type { CutIssue } from './types.ts';

const KEYS: Readonly<Record<CutIssue, MessageKey>> = {
  unsupported: 'bg.issue.unsupported',
  'too-large': 'bg.issue.tooLarge',
  'too-many-pixels': 'bg.issue.tooManyPixels',
  'out-of-memory': 'bg.issue.memory',
  // The result is always a PNG, which every browser can save.
  'format-unsupported': 'bg.issue.failed',
  'model-unavailable': 'bg.issue.model',
  failed: 'bg.issue.failed',
};

/** The sentence that tells the visitor why `name` cannot be used or cut. */
export function cutIssueText(issue: CutIssue, name: string): string {
  return t(KEYS[issue], {
    name,
    max: MAX_PIXELS / 1_000_000,
    side: MAX_SIDE,
    size: formatBytes(MAX_FILE_BYTES, i18n.locale),
  });
}
