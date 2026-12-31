import { normalisePath } from '../app/router/match.ts';

/**
 * Addresses of the account pages (#141). The shell imports this module for its routes and the header, so
 * it stays free of the API client and of the pages themselves.
 */

/** The account of the signed-in person; asks for a sign-in when there is none. */
export const ACCOUNT_PATH = '/account';
export const LOGIN_PATH = '/login';
/** The page a provider of single sign-on sends the browser back to; the server builds the address too (`redirect_uri`). */
export const PROVIDER_PATH = `${LOGIN_PATH}/oidc`;
/** The address of the invitation links (`#invitation=`). */
export const REGISTER_PATH = '/register';
/** The address of the reset links (`#token=`), and the place to ask for one. */
export const RESET_PATH = '/password-reset';
export const PASSWORD_PATH = `${ACCOUNT_PATH}/password`;
export const SECOND_FACTOR_PATH = `${ACCOUNT_PATH}/second-factor`;
export const PASSKEYS_PATH = `${ACCOUNT_PATH}/passkeys`;
/** The own account and the provider of single sign-on: linking and unlinking. */
export const LINKS_PATH = `${ACCOUNT_PATH}/provider`;
/** The sessions of the own account (#512). */
export const SESSIONS_PATH = `${ACCOUNT_PATH}/sessions`;
export const TOKENS_PATH = `${ACCOUNT_PATH}/tokens`;
/** A copy of the account, and its deletion (#41). */
export const DATA_PATH = `${ACCOUNT_PATH}/data`;
/** What the own sites use (#50). */
export const USAGE_PATH = `${ACCOUNT_PATH}/usage`;
/** A folder or an archive as the new version of an own site (#52). */
export const UPLOAD_PATH = `${ACCOUNT_PATH}/upload`;
/** The own texts and their edit links (#51). */
export const TEXTS_PATH = `${ACCOUNT_PATH}/texts`;
/** The address of the edit links (`#text=`): for whoever has one, without an account, so it is no page of the account. */
export const EDIT_PATH = '/edit';
/** Files or a text without an account (#54): no page of the account either. */
export const ANONYMOUS_PATH = '/upload';
/** The admin area (#39); its pages are one segment below (`src/admin/pages.ts`). */
export const ADMIN_PATH = '/admin';

/** Query parameter of the login page: where to go after the sign-in, read with `returnPath` only. */
const NEXT = 'next';

/** Stands in for the app's own address: a target that resolves to another host is not ours. */
const BASE = 'http://app.invalid';

/** Whether the header entry is the current one: the pages of this module and everything of the account and the admin area. */
export function isAccountArea(path: string): boolean {
  return (
    [LOGIN_PATH, PROVIDER_PATH, REGISTER_PATH, RESET_PATH, ACCOUNT_PATH, ADMIN_PATH].includes(
      path,
    ) ||
    path.startsWith(`${ACCOUNT_PATH}/`) ||
    path.startsWith(`${ADMIN_PATH}/`)
  );
}

/** `page` of this app, which leads on to `next` when it is done. */
export function withNext(page: string, next: string): string {
  return `${page}?${NEXT}=${encodeURIComponent(next)}`;
}

/** The login page that leads back to `path` of this app. */
export function loginPath(path: string): string {
  return withNext(LOGIN_PATH, path);
}

/**
 * Where to go after a sign-in: the `next` of the query when it is a path of this app, else the account
 * page. The value comes from the address bar, so anybody can write it: it is resolved like the browser
 * would, and anything that ends at another host (`https://…`, `//host`, `/\host`, a tab or newline in
 * between, dot segments that leave `//host` behind) or at the login page itself, or the page a provider sends people back to, is dropped.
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
    [LOGIN_PATH, PROVIDER_PATH].includes(normalisePath(url.pathname))
  ) {
    return ACCOUNT_PATH;
  }
  return `${url.pathname}${url.search}`;
}
