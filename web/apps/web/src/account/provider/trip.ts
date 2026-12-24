import type { components } from '@stuffcloud/api-client';
import { returnPath } from '../paths.ts';

/**
 * The way to the provider of single sign-on and back (#36, ADR 0043). The page load ends on the way, so
 * the page to go on to is kept in the storage of this tab, and nothing else: no `state`, no code and nothing
 * about the person. What the provider says comes in the address and leaves it as soon as it is read.
 */

const KEY = 'stuffcloud.provider-next';

/** Keeps the page to go to after the sign-in, for the one return of this tab. */
export function keepNext(path: string, win: Window = window): void {
  try {
    win.sessionStorage.setItem(KEY, path);
  } catch {
    // No storage: the way back ends at the account page.
  }
}

/** The page that was kept, once; the account page when there is none. It is checked like an address (`returnPath`). */
export function takeNext(win: Window = window): string {
  let next: string | null = null;
  try {
    next = win.sessionStorage.getItem(KEY);
    win.sessionStorage.removeItem(KEY);
  } catch {
    // As in `keepNext`.
  }
  return returnPath(new URLSearchParams({ next: String(next) }));
}

export type Returned =
  /** The address has no answer: it was opened by hand, or the page was loaded again. */
  | { readonly kind: 'nothing' }
  /** The provider says no; `denied`: it did not let the person in, or they changed their mind. */
  | { readonly kind: 'provider-says-no'; readonly denied: boolean }
  | { readonly kind: 'answer'; readonly answer: components['schemas']['ProviderAnswer'] };

/**
 * Takes what the provider sent back out of the address bar and the history entry, so that it is in memory only.
 * An error is one of two kinds here: its text was written elsewhere and is never shown.
 */
export function takeReturned(win: Window = window): Returned {
  const { pathname, search } = win.location;
  if (search === '') {
    return { kind: 'nothing' };
  }
  win.history.replaceState(win.history.state, '', pathname);
  const query = new URLSearchParams(search);
  const error = query.get('error');
  if (error !== null) {
    return { kind: 'provider-says-no', denied: error === 'access_denied' };
  }
  const [state, code, iss] = [query.get('state'), query.get('code'), query.get('iss')];
  return state === null || code === null
    ? { kind: 'nothing' }
    : { kind: 'answer', answer: { state, code, iss } };
}
