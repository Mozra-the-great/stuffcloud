import { describe, expect, it } from 'vitest';
import { pathAfterSignIn } from '../src/account/factor-needed/path.ts';
import {
  ACCOUNT_PATH,
  isAccountArea,
  LOGIN_PATH,
  loginPath,
  returnPath,
  withNext,
} from '../src/account/paths.ts';
import { random, whole } from './raster-helpers.ts';

const ORIGIN = 'https://stuff.example';

function target(next: string): string {
  return returnPath(new URLSearchParams({ next }));
}

describe('the addresses of the account pages', () => {
  it('are fixed', () => {
    expect([ACCOUNT_PATH, LOGIN_PATH]).toEqual(['/account', '/login']);
  });

  it('mark the header entry on the login page and on everything of the account', () => {
    for (const path of [
      '/login',
      '/login/oidc',
      '/register',
      '/password-reset',
      '/account',
      '/account/password',
      '/account/second-factor',
      '/account/passkeys',
      '/account/sessions',
      '/account/tokens',
      '/account/data',
      '/account/upload',
      '/account/texts',
      '/account/usage',
      '/admin',
      '/admin/season',
    ]) {
      expect(isAccountArea(path), path).toBe(true);
    }
    for (const path of [
      '/',
      '/tools',
      '/accounts',
      '/administration',
      '/login/x',
      '/login/oidc/x',
      '/register/x',
      '/password-resets',
      '/tools/account',
      '/x/account/',
    ]) {
      expect(isAccountArea(path), path).toBe(false);
    }
  });

  it('lead from the login page back to the page that asked for it', () => {
    expect(loginPath('/account')).toBe('/login?next=%2Faccount');
    const url = new URL(loginPath('/tools?category=pdf&x=1#y'), ORIGIN);
    expect(url.pathname).toBe('/login');
    expect(url.hash).toBe('');
    expect(returnPath(url.searchParams)).toBe('/tools?category=pdf&x=1');
  });
});

describe('pathAfterSignIn', () => {
  const held = { kind: 'factor-missing' };

  it('is where they wanted to go, for an account that needs nothing first', () => {
    expect(pathAfterSignIn({ kind: 'signed-in' }, '/admin/users')).toBe('/admin/users');
    expect(pathAfterSignIn({ kind: 'signed-out' }, '/account')).toBe('/account');
  });

  it('is the set-up of the second factor for an account that needs one, and leads on', () => {
    const path = pathAfterSignIn(held, '/tools?category=pdf&x=1');
    expect(path).toBe('/account/second-factor?next=%2Ftools%3Fcategory%3Dpdf%26x%3D1');
    expect(path).toBe(withNext('/account/second-factor', '/tools?category=pdf&x=1'));
    expect(returnPath(new URL(path, ORIGIN).searchParams)).toBe('/tools?category=pdf&x=1');
  });

  it.each([
    '/account/second-factor',
    '/account/second-factor?next=%2Fadmin',
    '/account/passkeys',
    '/account/passkeys/',
    '/account/data',
  ])('is %s itself, which works without a second factor', (path) => {
    expect(pathAfterSignIn(held, path)).toBe(path);
  });
});

describe('the way of an account that is locked (ADR 0080)', () => {
  it.each(['/tools', '/account/passkeys', '/account/data'])('from %s is one page', (path) => {
    expect(pathAfterSignIn({ kind: 'factor-overdue' }, path)).toBe(
      withNext('/account/second-factor', path),
    );
  });

  it('stays at that page', () => {
    const path = '/account/second-factor?next=%2Fadmin';
    expect(pathAfterSignIn({ kind: 'factor-overdue' }, path)).toBe(path);
  });
});

describe('returnPath', () => {
  it('takes a path of the app, with its query and without its fragment', () => {
    expect(target('/')).toBe('/');
    expect(target('/account/password')).toBe('/account/password');
    expect(target('/tools?category=pdf')).toBe('/tools?category=pdf');
    expect(target('/tools#x')).toBe('/tools');
    expect(target('/loginx')).toBe('/loginx');
    expect(target('/tools?u=https://other.example')).toBe('/tools?u=https://other.example');
  });

  it('goes to the account without a target', () => {
    expect(returnPath(new URLSearchParams())).toBe('/account');
    expect(target('')).toBe('/account');
  });

  it.each([
    'https://other.example/',
    'javascript:alert(1)',
    'data:text/html,x',
    'other.example',
    'tools',
    ' /tools',
    '?x',
    '//other.example',
    '///other.example',
    '/\\other.example',
    '/\\/other.example',
    '\\\\other.example',
    '/\t/other.example',
    '/\n/other.example',
    '/\r\\other.example',
    '/..//other.example',
    '/.//other.example',
    '/%2e%2e//other.example',
    '/x/..//other.example/y',
    '//app.invalid:81/x',
    '//app.invalid@other.example/',
    'http://app.invalid/x',
    '//',
    '//[',
  ])('drops %j', (next) => {
    expect(target(next)).toBe('/account');
  });

  it('never leads back to the login page itself', () => {
    for (const next of [
      '/login',
      '/login/',
      '/login?next=/login',
      '/x/../login',
      '/login/oidc',
      '/login/oidc/?code=x',
    ]) {
      expect(target(next), next).toBe('/account');
    }
  });

  it('stays on the own origin whatever it is given (property)', () => {
    const next = random(141);
    const pieces = [
      '/',
      '\\',
      '.',
      '..',
      '%2f',
      '%5c',
      '%2e',
      '\t',
      '\n',
      '@',
      ':',
      '?',
      '#',
      'a',
      'other.example',
      'https:',
      ' ',
    ];
    for (let run = 0; run < 5_000; run += 1) {
      const text = Array.from(
        { length: whole(next, 0, 8) },
        () => pieces[whole(next, 0, pieces.length - 1)] ?? '',
      ).join('');
      // What the router does with it.
      const url = new URL(target(`/${text}`), `${ORIGIN}/login`);
      expect(url.origin, JSON.stringify(text)).toBe(ORIGIN);
      expect(url.pathname, JSON.stringify(text)).not.toBe('/login');
    }
  });
});
