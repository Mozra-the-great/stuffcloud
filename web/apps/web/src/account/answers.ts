import type { components } from '@stuffcloud/api-client';

/**
 * What the pages take from the answers of the API: the shape is checked, because an address without an
 * API behind it answers with the app's own HTML page or with the error page of a proxy.
 */

type ApiSessionState = components['schemas']['SessionState'];

/** The kinds of codes; the strings of `methods` in the API. */
export type CodeMethod = 'totp' | 'recovery_code';
/** How the second step can be answered. */
export type StepMethod = CodeMethod | 'passkey';

const METHODS: readonly StepMethod[] = ['totp', 'passkey', 'recovery_code'];

/** The open second step of a login. It lives in memory only, for as long as the login page is open. */
export interface Challenge {
  readonly challenge: string;
  /** What the server offers and the page can ask for, in this order; never empty. */
  readonly methods: readonly StepMethod[];
}

export function isRecord(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === 'object' && value !== null;
}

/** An answer of the session endpoints; one with a session names its account. */
export type SessionAnswer =
  | (ApiSessionState & { readonly authenticated: false })
  | (ApiSessionState & {
      readonly authenticated: true;
      readonly user: NonNullable<ApiSessionState['user']>;
    });

export function isSessionState(value: unknown): value is SessionAnswer {
  if (
    !isRecord(value) ||
    typeof value['authenticated'] !== 'boolean' ||
    typeof value['csrf_token'] !== 'string' ||
    value['csrf_token'] === ''
  ) {
    return false;
  }
  return (
    !value['authenticated'] ||
    (isRecord(value['user']) && typeof value['user']['login'] === 'string')
  );
}

/** An answer that gave the session new tokens. */
export function isRotation(
  value: unknown,
): value is Pick<components['schemas']['StepUpState'], 'csrf_token' | 'recovery_codes_remaining'> {
  return isRecord(value) && typeof value['csrf_token'] === 'string' && value['csrf_token'] !== '';
}

/** The challenge of a `202`, or `undefined` when the answer is none this page can continue with. */
export function readChallenge(value: unknown): Challenge | undefined {
  if (!isRecord(value) || typeof value['challenge'] !== 'string') {
    return undefined;
  }
  const offered = value['methods'];
  const methods = Array.isArray(offered)
    ? METHODS.filter((method) => offered.includes(method))
    : [];
  return methods.length === 0 ? undefined : { challenge: value['challenge'], methods };
}

/** Whether a problem document (RFC 9457) is of the kind `marker` (docs/api/problems.md). */
export function isProblem(error: unknown, marker: string): boolean {
  return (
    isRecord(error) && typeof error['type'] === 'string' && error['type'].endsWith(`#${marker}`)
  );
}

/**
 * The fields a `422` names, with the kind of the problem (`taken`, `invalid_value`, …): the `errors` of a
 * problem document, by the name of the member. The sentences of the server are English and stay out.
 */
export function readFields(error: unknown): ReadonlyMap<string, string> {
  const errors = isRecord(error) ? error['errors'] : undefined;
  const fields = new Map<string, string>();
  // Stryker disable next-line ArrayDeclaration: the mutant's only entry is a text, which the check below skips like no entry at all
  for (const entry of Array.isArray(errors) ? (errors as readonly unknown[]) : []) {
    if (
      isRecord(entry) &&
      typeof entry['pointer'] === 'string' &&
      typeof entry['code'] === 'string'
    ) {
      fields.set(entry['pointer'].replace('/', ''), entry['code']);
    }
  }
  return fields;
}

/** The seconds of a `Retry-After` header; `undefined` when it is missing or not a number of seconds. */
export function retryAfter(headers: Headers): number | undefined {
  const value = String(headers.get('retry-after'));
  return /^\d{1,9}$/.test(value) ? Math.max(1, Number(value)) : undefined;
}
