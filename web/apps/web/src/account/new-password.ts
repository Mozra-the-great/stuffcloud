import type { AccountKey } from '../i18n/pages/account.ts';

/** What is wrong with a field, as a key: the text follows the language of the page. */
export type FieldErrors = Readonly<Partial<Record<string, AccountKey>>>;

/** The two fields of a new password. */
export interface NewPassword {
  readonly password: string;
  readonly repeated: string;
}

/**
 * What the page can see for itself. The rules of a password are the server's (its minimum length is
 * configured there), so only an empty field and a slip of the finger are caught here.
 */
export function newPasswordErrors({ password, repeated }: NewPassword): FieldErrors {
  if (password === '') {
    return { 'new-password': 'password.newMissing' };
  }
  return password === repeated ? {} : { 'repeat-password': 'password.repeatWrong' };
}

/** The first of `names` that has an error: the field the visitor goes on in. */
export function firstWrong(names: readonly string[], errors: FieldErrors): string | undefined {
  return names.find((name) => errors[name] !== undefined);
}
