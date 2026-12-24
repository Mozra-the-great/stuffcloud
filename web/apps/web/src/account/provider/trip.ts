import type { components } from '@stuffcloud/api-client';
import { returnPath } from '../paths.ts';

/**
 * The way to the provider of single sign-on and back (#36, ADR 0043). The page load ends on the way, so
 * why the visitor left and the page to go on to are kept in the storage of this tab, and nothing else: no `state`, no code and nothing
 * about the person. What the provider says comes in the address and leaves it as soon as it is read.
 */

const KEY = 'stuffcloud.provider-trip';

const PURPOSES = ['sign-in', 'link', 'step-up'] as const;

/** What the visitor went to the provider for. */
export type Purpose = (typeof PURPOSES)[number];

export interface Trip {
  readonly purpose: Purpose;
  /** The page to go on to. */
  readonly next: string;
}

/** Keeps why the visitor leaves and where they go on afterwards, for the one return of this tab. */
export function keepTrip({ purpose, next }: Trip, win: Window = window): void {
  try {
    win.sessionStorage.setItem(KEY, `${purpose} ${next}`);
  } catch {
    // No storage: the way back is taken for a sign-in, which the server refuses if it was none.
  }
}

/**
 * What was kept, once; a sign-in that ends at the account page when there is nothing. The page is checked like an
 * address (`returnPath`).
 */
export function takeTrip(win: Window = window): Trip {
  let kept: string | null = null;
  try {
    kept = win.sessionStorage.getItem(KEY);
    win.sessionStorage.removeItem(KEY);
  } catch {
    // As in `keepTrip`.
  }
  const [name, next] = String(kept).split(' ');
  return {
    purpose: PURPOSES.find((one) => one === name) ?? 'sign-in',
    next: returnPath(new URLSearchParams({ next: String(next) })),
  };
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
