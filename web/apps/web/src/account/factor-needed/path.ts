import { normalisePath } from '../../app/router/match.ts';
import { DATA_PATH, PASSKEYS_PATH, SECOND_FACTOR_PATH, withNext } from '../paths.ts';

/** What works for an account that has to set up a second factor first (ADR 0077). */
const WITHOUT_FACTOR: readonly string[] = [SECOND_FACTOR_PATH, PASSKEYS_PATH, DATA_PATH];

/**
 * Where somebody goes who has a session now and wants to go to `next`: there, or to the set-up of the second factor
 * that the server asks for, which leads on to `next`.
 */
export function pathAfterSignIn(view: { readonly kind: string }, next: string): string {
  const path = next.replace(/\?.*$/, '');
  return view.kind !== 'factor-missing' || WITHOUT_FACTOR.includes(normalisePath(path))
    ? next
    : withNext(SECOND_FACTOR_PATH, next);
}
