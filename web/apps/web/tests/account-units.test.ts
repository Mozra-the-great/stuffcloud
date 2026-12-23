import { afterEach, describe, expect, it } from 'vitest';
import { isProblem, isSessionState, readChallenge, retryAfter } from '../src/account/answers.ts';
import { readCode } from '../src/account/code.ts';
import { focusField, keepingFocus } from '../src/account/focus.ts';
import { waitOf } from '../src/account/wait.ts';

const TOKEN = 'a'.repeat(64);

describe('isSessionState', () => {
  it('takes an answer without and with a session', () => {
    expect(isSessionState({ authenticated: false, csrf_token: TOKEN })).toBe(true);
    expect(
      isSessionState({ authenticated: true, csrf_token: TOKEN, user: { login: 'alice' } }),
    ).toBe(true);
  });

  it.each([
    ['nothing', undefined],
    ['null', null],
    ['a page of HTML', '<!doctype html>'],
    ['an empty object', {}],
    ['no token', { authenticated: false }],
    ['an empty token', { authenticated: false, csrf_token: '' }],
    ['a token of another type', { authenticated: false, csrf_token: 1 }],
    ['no answer to the question', { csrf_token: TOKEN }],
    ['another type of answer', { authenticated: 'yes', csrf_token: TOKEN }],
    ['a session of nobody', { authenticated: true, csrf_token: TOKEN }],
    ['a session of null', { authenticated: true, csrf_token: TOKEN, user: null }],
    ['a user without a name', { authenticated: true, csrf_token: TOKEN, user: {} }],
  ])('refuses %s', (_name, value) => {
    expect(isSessionState(value)).toBe(false);
  });
});

describe('readChallenge', () => {
  it('keeps the challenge and the methods the page knows, the app first', () => {
    expect(
      readChallenge({ challenge: 'x', methods: ['recovery_code', 'later', 'passkey', 'totp'] }),
    ).toEqual({
      challenge: 'x',
      methods: ['totp', 'passkey', 'recovery_code'],
    });
    expect(readChallenge({ challenge: 'x', methods: ['recovery_code'] })?.methods).toEqual([
      'recovery_code',
    ]);
  });

  it.each([
    ['nothing', undefined],
    ['null', null],
    ['no challenge', { methods: ['totp'] }],
    ['a challenge of another type', { challenge: 1, methods: ['totp'] }],
    ['no methods', { challenge: 'x' }],
    ['a text instead of the list', { challenge: 'x', methods: 'totp' }],
    ['an empty list', { challenge: 'x', methods: [] }],
    ['only methods the page does not know', { challenge: 'x', methods: ['later'] }],
  ])('refuses %s', (_name, value) => {
    expect(readChallenge(value)).toBeUndefined();
  });
});

describe('isProblem', () => {
  it('compares the marker at the end of the type', () => {
    const type = 'https://docs.example/problems.md#second-factor-locked';
    expect(isProblem({ type }, 'second-factor-locked')).toBe(true);
    expect(isProblem({ type }, 'factor-locked')).toBe(false);
    expect(isProblem({ type: `${type}x` }, 'second-factor-locked')).toBe(false);
    for (const other of [undefined, null, '', type, {}, { type: 1 }]) {
      expect(isProblem(other, 'second-factor-locked')).toBe(false);
    }
  });
});

describe('retryAfter', () => {
  it.each([
    ['1', 1],
    ['30', 30],
    ['86400', 86_400],
    ['999999999', 999_999_999],
    // "At once" is said as one second, never as none.
    ['0', 1],
  ])('reads %s', (value, seconds) => {
    expect(retryAfter(new Headers({ 'retry-after': value }))).toBe(seconds);
  });

  it.each(['', '-1', '1.5', '10s', 'x10', '1000000000', 'Tue, 22 Dec 2026 12:00:00 GMT'])(
    'ignores %j',
    (value) => {
      expect(retryAfter(new Headers({ 'retry-after': value }))).toBeUndefined();
    },
  );

  it('knows no wait without the header', () => {
    expect(retryAfter(new Headers())).toBeUndefined();
  });
});

describe('waitOf', () => {
  it.each([
    [1, 'seconds', 1],
    [59, 'seconds', 59],
    [60, 'minutes', 1],
    [61, 'minutes', 2],
    [120, 'minutes', 2],
    [3_600, 'minutes', 60],
    [7_199, 'minutes', 120],
    [7_200, 'hours', 2],
    [7_201, 'hours', 3],
    [86_400, 'hours', 24],
  ] as const)('%i seconds are %s %i', (seconds, unit, count) => {
    expect(waitOf(seconds)).toEqual({ unit, count });
  });
});

describe('readCode', () => {
  it('takes six digits as people write them', () => {
    for (const text of ['123456', '123 456', '123-456', ' 1 2 3 4 5 6 ', '123\t456']) {
      expect(readCode('totp', text), text).toBe('123456');
    }
  });

  it('refuses what is no code of the app', () => {
    for (const text of ['', '12345', '1234567', '12345a', 'x123456', '123456x', '123.456']) {
      expect(readCode('totp', text), text).toBeUndefined();
    }
  });

  it('takes a recovery code in any case, with or without its hyphens', () => {
    expect(readCode('recovery_code', 'ABCD-EFGH-IJKL-MNOP')).toBe('ABCDEFGHIJKLMNOP');
    expect(readCode('recovery_code', 'abcd efgh ijkl mn27')).toBe('abcdefghijklmn27');
  });

  it('refuses what is no recovery code', () => {
    const fifteen = 'A'.repeat(15);
    for (const text of ['', fifteen, `${fifteen}AA`, `${fifteen}1`, `${fifteen}8`, `${fifteen}_`]) {
      expect(readCode('recovery_code', text), text).toBeUndefined();
    }
    expect(readCode('recovery_code', '123456')).toBeUndefined();
    expect(readCode('totp', 'A'.repeat(16))).toBeUndefined();
  });
});

describe('keepingFocus', () => {
  afterEach(() => {
    document.body.replaceChildren();
  });

  function button(): HTMLButtonElement {
    const element = document.createElement('button');
    document.body.append(element);
    return element;
  }

  it('gives the focus back when the work left it nowhere, and passes the result on', async () => {
    const element = button();
    element.focus();
    const result = await keepingFocus(() => {
      element.blur();
      expect(document.activeElement).toBe(document.body);
      return Promise.resolve('done');
    });
    expect(result).toBe('done');
    expect(document.activeElement).toBe(element);
  });

  it('leaves the focus where the work has put it', async () => {
    const [first, second] = [button(), button()];
    first.focus();
    await keepingFocus(() => {
      second.focus();
      return Promise.resolve();
    });
    expect(document.activeElement).toBe(second);
  });

  it('leaves the focus alone when the visitor waits for something else by then', async () => {
    const element = button();
    element.focus();
    let still = true;
    await keepingFocus(
      () => {
        element.blur();
        still = false;
        return Promise.resolve();
      },
      () => still,
    );
    expect(document.activeElement).toBe(document.body);
  });

  it('does nothing when nothing had the focus', async () => {
    button();
    await keepingFocus(() => Promise.resolve());
    expect(document.activeElement).toBe(document.body);
  });
});

describe('focusField', () => {
  const focused = (html: string, name = 'a'): string | undefined => {
    document.body.innerHTML = html;
    focusField(document.body, name);
    return document.activeElement?.id;
  };

  it('goes to the field of that name', () => {
    expect(focused('<input id="1" name="b"><textarea id="2" name="a"></textarea>')).toBe('2');
  });

  it('goes to the chosen radio button of a group, or to the first', () => {
    const radio = (id: string, more = ''): string =>
      `<input type="radio" name="a" id="${id}" ${more}>`;
    expect(focused(radio('1') + radio('2', 'checked'))).toBe('2');
    expect(focused(radio('1') + radio('2'))).toBe('1');
  });

  it('does nothing without such a field or without a form', () => {
    expect(focused('<input id="1" name="b">')).toBe('');
    expect(() => {
      focusField(undefined, 'a');
      focusField(null, 'a');
    }).not.toThrow();
  });
});
