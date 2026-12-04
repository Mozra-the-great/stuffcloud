import { i18n, t, type MessageKey } from '../../i18n/index.ts';
import { formatBytes } from '../../pdf/format.ts';
import { MAX_TOTAL_INPUT_BYTES, MAX_TOTAL_PAGES } from '../../pdf/limits.ts';
import { MAX_PASSWORD_BYTES, type OptionsProblem } from './options.ts';
import type { ProtectIssue } from './types.ts';

const ISSUE_KEYS: Readonly<Record<ProtectIssue, MessageKey>> = {
  broken: 'pdf.issue.broken',
  'too-large': 'pdf.issue.tooLarge',
  'out-of-memory': 'pdf.issue.memory',
  'already-protected': 'pdfprot.issue.alreadyProtected',
  'not-protected': 'pdfprot.issue.notProtected',
  'wrong-password': 'pdfprot.issue.wrongPassword',
  'owner-required': 'pdfprot.issue.ownerRequired',
  unverified: 'pdfprot.issue.unverified',
  engine: 'pdfprot.issue.engine',
};

/** The sentence that tells the visitor why `name` could not be protected or unlocked. */
export function protectIssueText(issue: ProtectIssue, name: string): string {
  return t(ISSUE_KEYS[issue], {
    name,
    size: formatBytes(MAX_TOTAL_INPUT_BYTES, i18n.locale),
    pages: MAX_TOTAL_PAGES,
  });
}

const PROBLEM_KEYS: Readonly<Record<OptionsProblem, MessageKey>> = {
  'no-password': 'pdfprot.problem.none',
  'open-password-invalid': 'pdfprot.problem.invalid',
  'owner-password-invalid': 'pdfprot.problem.invalid',
  'same-passwords': 'pdfprot.problem.same',
  'restrictions-need-owner': 'pdfprot.problem.restrictions',
  'nothing-to-protect': 'pdfprot.problem.nothing',
};

/** What is wrong with the form, as a sentence. */
export function optionsProblemText(problem: OptionsProblem): string {
  return t(PROBLEM_KEYS[problem], { max: MAX_PASSWORD_BYTES });
}
