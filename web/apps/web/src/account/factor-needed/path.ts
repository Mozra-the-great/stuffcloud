import { normalisePath } from '../../app/router/match.ts';
import { DATA_PATH, PASSKEYS_PATH, SECOND_FACTOR_PATH, withNext } from '../paths.ts';

/** What works for an account that has to set up a second factor first (ADR 0077). */
const WITHOUT_FACTOR: readonly string[] = [SECOND_FACTOR_PATH, PASSKEYS_PATH, DATA_PATH];

/** What the web page has for an account whose time for that is over (ADR 0080): it says so, and signs out. */
const WHILE_LOCKED: readonly string[] = [SECOND_FACTOR_PATH];

const OPEN: Readonly<Partial<Record<string, readonly string[]>>> = {
  'factor-missing': WITHOUT_FACTOR,
  'factor-overdue': WHILE_LOCKED,
};

/**
 * Where somebody goes who has a session now and wants to go to `next`: there, or to the set-up of the second factor
 * that the server asks for, which leads on to `next`. The same page tells an account that is locked for it.
 */
export function pathAfterSignIn(view: { readonly kind: string }, next: string): string {
  const path = next.replace(/\?.*/, '');
  return OPEN[view.kind]?.includes(normalisePath(path)) === false
    ? withNext(SECOND_FACTOR_PATH, next)
    : next;
}
