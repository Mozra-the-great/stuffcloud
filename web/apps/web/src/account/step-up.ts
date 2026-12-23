import { outcomeOf, type SignedOut, type WrongFields } from './outcomes.ts';
import { tokenParams, type Failure, type SessionStore } from './session.ts';

export type StepUpResult =
  | {
      readonly kind: 'confirmed';
      /** How many recovery codes are left, when the confirmation used one. */
      readonly recoveryCodesLeft: number | undefined;
    }
  | { readonly kind: 'password-wrong' }
  /** The account has a second factor: ask for a code. */
  | { readonly kind: 'code-needed' }
  | { readonly kind: 'code-wrong' }
  | SignedOut
  | WrongFields
  | Failure;

/**
 * Confirms the session with the password, and a code when the account has a second factor. The server
 * takes some changes only from a session that did so in the last five minutes (ADR 0020).
 */
export async function stepUp(
  session: SessionStore,
  password: string,
  code: string | undefined,
): Promise<StepUpResult> {
  const reply = await session.write((client, token) =>
    client.POST('/api/v1/auth/step-up', {
      params: tokenParams(token),
      // Stryker disable next-line ConditionalExpression: a field that is `undefined` is not in the JSON that is sent; only its type asks for this
      body: { password, ...(code === undefined ? {} : { code }) },
    }),
  );
  const fresh = session.renew(reply?.data);
  if (fresh !== undefined) {
    return { kind: 'confirmed', recoveryCodesLeft: fresh.recoveryCodesLeft };
  }
  // An answer that is a success but not one of this API is no answer.
  const outcome = outcomeOf(reply?.data === undefined ? reply : undefined);
  if (outcome.kind !== 'fields') {
    return outcome;
  }
  const problem = outcome.fields.get('code');
  if (problem !== undefined) {
    return { kind: problem === 'missing_field' ? 'code-needed' : 'code-wrong' };
  }
  return outcome.fields.has('password') ? { kind: 'password-wrong' } : outcome;
}
