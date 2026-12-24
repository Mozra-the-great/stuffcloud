import type { components } from '@stuffcloud/api-client';
import { isRecord } from '../account/answers.ts';

/** A secret in the form of a settings group (#152, ADR 0010): where it comes from, and what is sent for that. */

export type SecretField = components['schemas']['SecretField'];

/** Every variable that can hold a secret begins like this. */
export const SECRET_PREFIX = 'STUFFCLOUD_SECRET_';

/** Where the secret comes from: there is none, the stored one, a variable of the server, or typed in now. */
export type SecretFrom = 'none' | 'stored' | 'ref' | 'value';

/** The secret of an answer, which never has its value; `undefined` when it is not understood. */
export function readSecret(value: unknown): SecretField | null | undefined {
  if (!isRecord(value)) {
    return value === null || value === undefined ? null : undefined;
  }
  if (typeof value['ref'] === 'string') {
    return { ref: value['ref'] };
  }
  return value['stored'] === true ? { stored: true } : undefined;
}

export function secretFrom(secret: SecretField | null): SecretFrom {
  if (secret === null) {
    return 'none';
  }
  return 'ref' in secret ? 'ref' : 'stored' in secret ? 'stored' : 'value';
}

/** The name of the variable, for the field of the form. */
export function refOf(secret: SecretField | null): string {
  return secret !== null && 'ref' in secret ? secret.ref : '';
}

/** What is sent. A value is taken as it was typed. */
export function secretOf(
  from: SecretFrom,
  typed: { readonly ref: string; readonly value: string },
): SecretField | null {
  switch (from) {
    case 'none':
      return null;
    case 'stored':
      return { stored: true };
    case 'ref':
      return { ref: typed.ref.trim() };
    case 'value':
      return { value: typed.value };
  }
}

/** Whether the name of a variable plainly is none. */
export function isWrongRef(from: SecretFrom, ref: string): boolean {
  return from === 'ref' && !ref.trim().startsWith(SECRET_PREFIX);
}
