import { isRecord } from './answers.ts';
import type { PromptProblem } from './webauthn.ts';

/** What every passkey ceremony has in common: the ones that sign and the one that makes a passkey (ADR 0031). */

/** So long before the end of a ceremony its prompt is closed: the answer still has to reach the server. */
export const CLOSE_BEFORE_MS = 10_000;

/** What can go wrong with a passkey, besides the failures of every request. */
export type PasskeyTrouble =
  | { readonly kind: 'prompt'; readonly problem: PromptProblem }
  /** The server does not know the passkey or did not take its answer; it does not say which. */
  | { readonly kind: 'passkey-refused' }
  /** The account has no passkey that works at this address (any more). */
  | { readonly kind: 'no-passkey' }
  /** The address of the app cannot have passkeys. */
  | { readonly kind: 'passkeys-off' };

/** A ceremony the server has started, with what the browser needs for it. */
export interface Ceremony<Options> {
  readonly ceremony: string;
  readonly options: Options;
}

/** The ceremony of an answer; `undefined` when it has none. */
export function ceremonyOf<Options extends { readonly timeout: number }>(
  data: unknown,
): Ceremony<Options> | undefined {
  return isRecord(data) &&
    typeof data['ceremony'] === 'string' &&
    isRecord(data['public_key']) &&
    typeof data['public_key']['timeout'] === 'number'
    ? { ceremony: data['ceremony'], options: data['public_key'] as unknown as Options }
    : undefined;
}
