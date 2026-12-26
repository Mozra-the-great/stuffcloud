import { t, type UploadKey } from '../../i18n/pages/upload.ts';
import { amountText } from '../amount.ts';
import type { Files } from '../usage/usage.ts';
import type { Mistake } from './check.ts';
import type { ArchiveFault, Sent } from './site.ts';

/** What the page says about files that the server would not take, or did not. */

const FAULTS: Readonly<Record<ArchiveFault, UploadKey>> = {
  unreadable: 'upload.fault.unreadable',
  ambiguous: 'upload.fault.ambiguous',
  encrypted: 'upload.fault.encrypted',
  link: 'upload.fault.link',
  'hidden-name': 'upload.fault.hidden-name',
  name: 'upload.fault.name',
  duplicate: 'upload.fault.duplicate',
  type: 'upload.fault.type',
  'too-much': 'upload.fault.too-much',
  ratio: 'upload.fault.ratio',
  'no-index': 'upload.noIndex',
};

/** The text, and the entry of the archive that it is about, when the server names one. */
function about(text: string, entry: string | undefined): string {
  return entry === undefined ? text : `${text} ${t('upload.at', { entry })}`;
}

/** Why the server does not take an archive. `ratio`: how many times its own size may come out of one. */
export function archiveText(
  { reason, entry }: Pick<Extract<Sent, { kind: 'archive-refused' }>, 'reason' | 'entry'>,
  ratio: number,
): string {
  const key = Object.entries(FAULTS).find(([name]) => name === reason)?.[1];
  // A newer server can know a reason that this page does not.
  return about(t(key ?? 'upload.fault.other', { ratio }), entry);
}

/** So many names are shown of a long list. */
export const MOST_NAMES = 5;

export const namesText = (names: readonly string[]): string =>
  names.slice(0, MOST_NAMES).join(', ');

export function mistakeText(
  mistake: Mistake | Extract<Sent, { kind: 'full' }>,
  { bytes, files, folders }: Files,
): string {
  switch (mistake.kind) {
    case 'empty':
      return t('upload.empty');
    case 'no-index':
      return t('upload.noIndex');
    case 'hidden': {
      const { paths } = mistake;
      return t('upload.hidden', { count: paths.length, names: namesText(paths) });
    }
    case 'too-many':
      return t('upload.tooMany', { count: mistake.files, most: files });
    case 'too-large':
      return t('upload.tooLarge', { size: amountText(mistake.bytes), most: amountText(bytes) });
    case 'full':
      return about(t('upload.full', { size: amountText(bytes), files, folders }), mistake.entry);
  }
}
