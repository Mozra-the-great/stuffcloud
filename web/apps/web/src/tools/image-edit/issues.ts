import { i18n } from '../../i18n/index.ts';
import { t, type MessageKey } from '../../i18n/tools/image-edit.ts';
import { MAX_PIXELS, MAX_SIDE } from '../../images/limits.ts';
import { formatBytes } from '../../pdf/format.ts';
import { MAX_FILE_BYTES } from './limits.ts';
import type { EditIssue } from './types.ts';

const KEYS: Readonly<Record<EditIssue, MessageKey>> = {
  unsupported: 'imgedit.issue.unsupported',
  'too-large': 'imgedit.issue.tooLarge',
  'too-many-pixels': 'imgedit.issue.tooManyPixels',
  'output-too-large': 'imgedit.issue.outputTooLarge',
  'out-of-memory': 'imgedit.issue.memory',
  'format-unsupported': 'imgedit.issue.format',
  failed: 'imgedit.issue.failed',
};

/** The sentence that tells the visitor why `name` cannot be used or edited. */
export function editIssueText(issue: EditIssue, name: string): string {
  return t(KEYS[issue], {
    name,
    max: MAX_PIXELS / 1_000_000,
    side: MAX_SIDE,
    size: formatBytes(MAX_FILE_BYTES, i18n.locale),
  });
}
