import type { CodeMethod } from './answers.ts';

/** What people type between the characters of a code. */
const SEPARATORS = /[\s-]/g;

const FORMS: Readonly<Record<CodeMethod, RegExp>> = {
  totp: /^[0-9]{6}$/,
  // 80 bits in base32, in any case (ADR 0020).
  recovery_code: /^[A-Z2-7]{16}$/i,
};

/**
 * The code as the server takes it, without the spaces and hyphens it is written with, or `undefined` when
 * the text cannot be one. A slip is then a hint at the field and not one of the few wrong attempts.
 */
export function readCode(method: CodeMethod, text: string): string | undefined {
  const code = text.replace(SEPARATORS, '');
  return FORMS[method].test(code) ? code : undefined;
}
