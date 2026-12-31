import { t } from '../../i18n/pages/anonymous.ts';
import type { Text } from '../desk/desk.svelte.ts';
import type { SiteFile } from '../upload/bundle.ts';
import { isLeftOut, mistakeIn } from '../upload/check.ts';
import { withoutFolder, type readDrop, type Selection } from '../upload/picked.ts';
import { archiveText, mistakeText } from '../upload/texts.ts';
import type { Files } from '../usage/usage.ts';
import { unzip } from './unzip.ts';

/** What somebody chose for a site without an account, as the files that are sent, or why that is no site (#54). */

export type Picked = Selection | Awaited<ReturnType<typeof readDrop>>;

export type Chosen =
  | { readonly kind: 'files'; readonly files: readonly SiteFile[] }
  | { readonly kind: 'mistake'; readonly text: Text };

/** The server unpacks nothing here, so what it does with an archive of an account is done before: no rubbish, no wrapping folders. */
export async function chosenOf(picked: Picked, most: Files): Promise<Chosen> {
  if (picked.kind === 'unreadable') {
    const { path } = picked;
    return { kind: 'mistake', text: () => t('upload.unreadable', { path }) };
  }
  let files: readonly SiteFile[];
  if (picked.kind === 'archive') {
    const unzipped = await unzip(picked.archive, most);
    if (unzipped.kind === 'fault') {
      const { reason, entry } = unzipped;
      return {
        kind: 'mistake',
        text: () =>
          reason === 'unreadable' ? t('anon.archive') : archiveText({ reason, entry }, 0),
      };
    }
    files = withoutFolder(unzipped.files);
  } else {
    files = picked.files.filter(({ path }) => !isLeftOut(path));
  }
  // Nothing happens to files that are not all in one folder, as when the first page is at the top.
  files = withoutFolder(files);
  const mistake = mistakeIn(files, most);
  return mistake === undefined
    ? { kind: 'files', files }
    : { kind: 'mistake', text: () => mistakeText(mistake, most) };
}
