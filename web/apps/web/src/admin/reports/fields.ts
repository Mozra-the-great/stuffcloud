import { t } from '../../i18n/pages/reports.ts';
import type { Text } from '../../account/desk/desk.svelte.ts';
import type { FieldErrors } from '../groups.ts';
import { errorsOf } from '../compare.ts';
import { MAX_MESSAGE, MAX_NOTE } from '../reports.ts';

/** The free texts of a moderator, and what can be wrong with them. The names are those of the API. */

const LONGEST = {
  note: MAX_NOTE,
  owner_message: MAX_MESSAGE,
  message: MAX_MESSAGE,
  appeal_note: MAX_NOTE,
  reason: MAX_NOTE,
} as const;
export type TextField = keyof typeof LONGEST;

/** The first of these that is too long, with what to say about it. */
export function tooLong(texts: Readonly<Partial<Record<TextField, string>>>): FieldErrors {
  return Object.fromEntries(
    Object.entries(LONGEST)
      .filter(([name, max]) => {
        const text = texts[name as TextField];
        return text !== undefined && Array.from(text).length > max;
      })
      .map(([name, max]) => [name, (): string => t('reports.noteLong', { max })]),
  );
}

const wrong: Text = () => t('reports.noteWrong');
const INVALID = Object.fromEntries(Object.keys(LONGEST).map((name) => [name, wrong]));

/** The fields that the server does not take; `undefined`: one of them is none of these. */
export const refusedTexts = (fields: ReadonlyMap<string, string>): FieldErrors | undefined =>
  errorsOf({ invalid: INVALID }, fields);

/** The name of the first field with an error, in the order of the form. */
export const firstOf = (errors: FieldErrors): string | undefined =>
  Object.keys(LONGEST).find((name) => errors[name] !== undefined);
