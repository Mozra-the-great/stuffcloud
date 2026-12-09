import type { Permissions, PrintRight, ProtectOptions } from './types.ts';

/**
 * The rules for the passwords and rights of a protected file, and how they become the options of
 * qpdf (ADR 0018). Pure: the page checks the form with them and the worker checks the message again.
 */

/** A password of the PDF security handler is cut at 127 bytes of UTF-8 (ISO 32000-2, 7.6.4.3.3): a longer one would open with its beginning only. */
export const MAX_PASSWORD_BYTES = 127;

/** Every right granted: the rights of a file that only has a password. */
export const ALL_ALLOWED: Permissions = {
  print: 'full',
  copy: true,
  edit: true,
  annotate: true,
  assemble: true,
};

export const PRINT_RIGHTS: readonly PrintRight[] = ['full', 'low', 'none'];

export type PasswordProblem = 'control' | 'too-long';

/**
 * The spelling a new password is stored in: NFKC, the normalisation SASLprep applies (ISO 32000-2,
 * 7.6.4.3.3), which Acrobat applies to what is typed when it opens a file. Ordinary text does not
 * change; a ligature or a full-width letter does, and it then matches what a viewer sends.
 */
export function storedPassword(password: string): string {
  return password.normalize('NFKC');
}

/**
 * What is wrong with a password, if anything: a control character (a line break would end the
 * password in a file, and a viewer's field cannot take it), or more than 127 bytes once stored.
 */
export function passwordProblem(password: string): PasswordProblem | undefined {
  const stored = storedPassword(password);
  if (/[\p{Cc}\p{Zl}\p{Zp}]/u.test(stored)) {
    return 'control';
  }
  return new TextEncoder().encode(stored).length > MAX_PASSWORD_BYTES ? 'too-long' : undefined;
}

/** Whether any right is withheld. */
export function isRestricted(permissions: Permissions): boolean {
  return (
    permissions.print !== 'full' ||
    !permissions.copy ||
    !permissions.edit ||
    !permissions.annotate ||
    !permissions.assemble
  );
}

export type OptionsProblem =
  /** Neither password is given. */
  | 'no-password'
  | 'open-password-invalid'
  | 'owner-password-invalid'
  /** Both passwords are given and are the same: the owner rights would be open to everyone who can open the file. */
  | 'same-passwords'
  /** A right is withheld but no owner password is given: nobody could enforce or lift it. */
  | 'restrictions-need-owner'
  /** No open password and every right granted: the file would open freely and allow everything. */
  | 'nothing-to-protect';

/** What is wrong with the options, in the order the form shows it; `undefined` when they can be used. */
export function optionsProblem(options: ProtectOptions): OptionsProblem | undefined {
  const { openPassword, ownerPassword, permissions } = options;
  if (openPassword === '' && ownerPassword === '') {
    return 'no-password';
  }
  if (passwordProblem(openPassword) !== undefined) {
    return 'open-password-invalid';
  }
  if (passwordProblem(ownerPassword) !== undefined) {
    return 'owner-password-invalid';
  }
  // Only an open password can equal the owner password here: with none, the owner password is not empty.
  if (storedPassword(openPassword) === storedPassword(ownerPassword)) {
    return 'same-passwords';
  }
  if (ownerPassword === '' && isRestricted(permissions)) {
    return 'restrictions-need-owner';
  }
  if (openPassword === '' && !isRestricted(permissions)) {
    return 'nothing-to-protect';
  }
  return undefined;
}

const yesNo = (allowed: boolean): 'y' | 'n' => (allowed ? 'y' : 'n');

/**
 * The qpdf arguments that write `output` from `input` with AES-256 (revision 6): the passwords, then
 * every right spelled out. qpdf refuses a file with an open password and an empty owner password
 * (anyone could take the owner rights), so `owner` is never empty: the tool passes a random one when
 * the visitor gave none.
 */
export function encryptArguments(
  input: string,
  output: string,
  openPassword: string,
  owner: string,
  permissions: Permissions,
): string[] {
  return [
    input,
    '--encrypt',
    // The passwords are values of options, never positional arguments: qpdf reads a positional
    // argument that starts with "-" as an option and one that starts with "@" as a file of arguments.
    `--user-password=${storedPassword(openPassword)}`,
    `--owner-password=${storedPassword(owner)}`,
    '--bits=256',
    `--print=${permissions.print}`,
    `--extract=${yesNo(permissions.copy)}`,
    `--modify-other=${yesNo(permissions.edit)}`,
    `--annotate=${yesNo(permissions.annotate)}`,
    `--form=${yesNo(permissions.annotate)}`,
    `--assemble=${yesNo(permissions.assemble)}`,
    '--',
    output,
  ];
}

/** The spellings of a password a file may have been protected with: as typed, then NFC, then NFKC, each once. */
export function passwordCandidates(password: string): string[] {
  return [...new Set([password, password.normalize('NFC'), password.normalize('NFKC')])];
}
