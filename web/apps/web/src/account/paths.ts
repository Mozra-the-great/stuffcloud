import { normalisePath } from '../app/router/match.ts';

/**
 * Addresses of the account pages (#141). The shell imports this module for its routes and the header, so
 * it stays free of the API client and of the pages themselves.
 */

/** The account of the signed-in person; asks for a sign-in when there is none. */
export const ACCOUNT_PATH = '/account';
export const LOGIN_PATH = '/login';
/** The address of the invitation links (`#invitation=`). */
export const REGISTER_PATH = '/register';
/** The address of the reset links (`#token=`), and the place to ask for one. */
export const RESET_PATH = '/password-reset';
export const PASSWORD_PATH = `${ACCOUNT_PATH}/password`;
export const SECOND_FACTOR_PATH = `${ACCOUNT_PATH}/second-factor`;
export const PASSKEYS_PATH = `${ACCOUNT_PATH}/passkeys`;
export const TOKENS_PATH = `${ACCOUNT_PATH}/tokens`;
/** A copy of the account, and its deletion (#41). */
export const DATA_PATH = `${ACCOUNT_PATH}/data`;
/** The admin area (#39); its pages are one segment below (`src/admin/pages.ts`). */
export const ADMIN_PATH = '/admin';

/** Query parameter of the login page: where to go after the sign-in, read with `returnPath` only. */
const NEXT = 'next';

/** Stands in for the app's own address: a target that resolves to another host is not ours. */
const BASE = 'http://app.invalid';

/** Whether the header entry is the current one: the pages of this module and everything of the account and the admin area. */
export function isAccountArea(path: string): boolean {
  return (
    [LOGIN_PATH, REGISTER_PATH, RESET_PATH, ACCOUNT_PATH, ADMIN_PATH].includes(path) ||
    path.startsWith(`${ACCOUNT_PATH}/`) ||
    path.startsWith(`${ADMIN_PATH}/`)
  );
}

/** The login page that leads back to `path` of this app. */
export function loginPath(path: string): string {
  return `${LOGIN_PATH}?${NEXT}=${encodeURIComponent(path)}`;
}

/**
 * Where to go after a sign-in: the `next` of the query when it is a path of this app, else the account
 * page. The value comes from the address bar, so anybody can write it: it is resolved like the browser
 * would, and anything that ends at another host (`https://…`, `//host`, `/\host`, a tab or newline in
 * between, dot segments that leave `//host` behind) or at the login page itself is dropped.
 */
export function returnPath(query: URLSearchParams): string {
  const next = String(query.get(NEXT));
  if (!next.startsWith('/')) {
    return ACCOUNT_PATH;
  }
  let url: URL;
  try {
    url = new URL(next, BASE);
  } catch {
    return ACCOUNT_PATH;
  }
  if (
    url.origin !== BASE ||
    url.pathname.startsWith('//') ||
    normalisePath(url.pathname) === LOGIN_PATH
  ) {
    return ACCOUNT_PATH;
  }
  return `${url.pathname}${url.search}`;
}
