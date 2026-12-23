/**
 * The secret of a link (`/register#invitation=…`, `/password-reset#token=…`). It travels in the fragment,
 * which a browser sends to no server and in no `Referer`. It is taken out of the address bar and the history
 * entry as soon as the page reads it, so it is in memory only: a reload, a copied address or a bookmark
 * does not have it.
 */
export type LinkSecret =
  /** The address has none. */
  | { readonly kind: 'none' }
  /** There is one, but it was cut or changed on its way. */
  | { readonly kind: 'broken' }
  | { readonly kind: 'secret'; readonly value: string };

/** 32 random bytes in lowercase hex, the form the server writes (`Token` in `crates/core`). */
const FORM = /^[0-9a-f]{64}$/;

export function takeSecret(name: string, win: Window = window): LinkSecret {
  const { hash, pathname, search } = win.location;
  const start = `#${name}=`;
  if (!hash.startsWith(start)) {
    return { kind: 'none' };
  }
  win.history.replaceState(win.history.state, '', `${pathname}${search}`);
  const value = hash.slice(start.length);
  return FORM.test(value) ? { kind: 'secret', value } : { kind: 'broken' };
}
