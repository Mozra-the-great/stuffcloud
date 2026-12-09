import { describe, expect, it } from 'vitest';
import {
  ALL_ALLOWED,
  encryptArguments,
  isRestricted,
  MAX_PASSWORD_BYTES,
  optionsProblem,
  passwordCandidates,
  passwordProblem,
  PRINT_RIGHTS,
  storedPassword,
} from '../../src/tools/pdf-protect/options.ts';
import type { ProtectOptions } from '../../src/tools/pdf-protect/types.ts';

const ok: ProtectOptions = { openPassword: 'open', ownerPassword: '', permissions: ALL_ALLOWED };

describe('passwords', () => {
  it('stores a password as NFKC: full-width letters and ligatures become plain ones, text stays', () => {
    expect(storedPassword('pass')).toBe('pass');
    expect(storedPassword('ｐａｓｓ')).toBe('pass');
    expect(storedPassword('ﬁle')).toBe('file');
    expect(storedPassword('e' + String.fromCharCode(0x301))).toBe(String.fromCharCode(0xe9));
  });

  it('takes 127 bytes of UTF-8 and refuses the 128th', () => {
    expect(MAX_PASSWORD_BYTES).toBe(127);
    expect(passwordProblem('a'.repeat(127))).toBeUndefined();
    expect(passwordProblem('a'.repeat(128))).toBe('too-long');
    // two bytes each: 63 of them are 126 bytes, 64 are 128
    expect(passwordProblem('ä'.repeat(63))).toBeUndefined();
    expect(passwordProblem('ä'.repeat(64))).toBe('too-long');
    expect(passwordProblem('')).toBeUndefined();
  });

  it('measures the stored spelling: a ligature that grows is counted as it will be written', () => {
    expect(passwordProblem('a'.repeat(125) + 'ﬁ')).toBeUndefined();
    expect(passwordProblem('a'.repeat(126) + 'ﬁ')).toBe('too-long');
  });

  it('refuses control characters, line and paragraph separators', () => {
    for (const code of [0, 9, 10, 13, 0x1f, 0x7f, 0x85, 0x9f, 0x2028, 0x2029]) {
      expect(passwordProblem(`a${String.fromCharCode(code)}b`), String(code)).toBe('control');
    }
    expect(passwordProblem(' ')).toBeUndefined();
    expect(passwordProblem(String.fromCharCode(0xa0))).toBeUndefined();
    expect(passwordProblem('ü ö-ß!?')).toBeUndefined();
  });

  it('tries a password as typed, then NFC, then NFKC, each once', () => {
    expect(passwordCandidates('plain')).toEqual(['plain']);
    const decomposed = 'e' + String.fromCharCode(0x301);
    expect(passwordCandidates(decomposed)).toEqual([decomposed, String.fromCharCode(0xe9)]);
    expect(passwordCandidates('ﬁ')).toEqual(['ﬁ', 'fi']);
    expect(passwordCandidates('')).toEqual(['']);
  });
});

describe('rights', () => {
  it('knows the print rights and that allowing everything is no restriction', () => {
    expect(PRINT_RIGHTS).toEqual(['full', 'low', 'none']);
    expect(isRestricted(ALL_ALLOWED)).toBe(false);
  });

  it.each([
    { print: 'low' },
    { print: 'none' },
    { copy: false },
    { edit: false },
    { annotate: false },
    { assemble: false },
  ] as const)('is restricted when one right is withheld: %j', (change) => {
    expect(isRestricted({ ...ALL_ALLOWED, ...change })).toBe(true);
  });
});

describe('optionsProblem', () => {
  it('accepts an open password, an owner password, or both', () => {
    expect(optionsProblem(ok)).toBeUndefined();
    expect(optionsProblem({ ...ok, ownerPassword: 'owner' })).toBeUndefined();
    expect(
      optionsProblem({
        openPassword: '',
        ownerPassword: 'owner',
        permissions: { ...ALL_ALLOWED, print: 'low' },
      }),
    ).toBeUndefined();
  });

  it('refuses a file that would open freely and allow everything: no open password and no right withheld', () => {
    expect(optionsProblem({ ...ok, openPassword: '', ownerPassword: 'owner' })).toBe(
      'nothing-to-protect',
    );
    for (const change of [
      { print: 'low' },
      { print: 'none' },
      { copy: false },
      { edit: false },
      { annotate: false },
      { assemble: false },
    ] as const) {
      expect(
        optionsProblem({
          openPassword: '',
          ownerPassword: 'o',
          permissions: { ...ALL_ALLOWED, ...change },
        }),
        JSON.stringify(change),
      ).toBeUndefined();
    }
  });

  it('needs at least one password', () => {
    expect(optionsProblem({ ...ok, openPassword: '' })).toBe('no-password');
  });

  it('refuses a password with a control character or over the length, in either field', () => {
    expect(optionsProblem({ ...ok, openPassword: 'a\nb' })).toBe('open-password-invalid');
    expect(optionsProblem({ ...ok, openPassword: 'a'.repeat(128) })).toBe('open-password-invalid');
    expect(optionsProblem({ ...ok, ownerPassword: 'a\tb' })).toBe('owner-password-invalid');
    expect(optionsProblem({ ...ok, ownerPassword: 'a'.repeat(128) })).toBe(
      'owner-password-invalid',
    );
    expect(optionsProblem({ ...ok, openPassword: '', ownerPassword: 'a\nb' })).toBe(
      'owner-password-invalid',
    );
  });

  it('refuses the same password twice, also when only the spelling differs', () => {
    expect(optionsProblem({ ...ok, ownerPassword: 'open' })).toBe('same-passwords');
    expect(optionsProblem({ ...ok, openPassword: 'ｐａｓｓ', ownerPassword: 'pass' })).toBe(
      'same-passwords',
    );
    expect(optionsProblem({ ...ok, ownerPassword: 'Open' })).toBeUndefined();
  });

  it('does not call an empty owner password the same as an empty open password', () => {
    expect(
      optionsProblem({
        openPassword: '',
        ownerPassword: 'owner',
        permissions: { ...ALL_ALLOWED, copy: false },
      }),
    ).toBeUndefined();
  });

  it('needs an owner password for any restriction', () => {
    const restricted = { ...ALL_ALLOWED, copy: false };
    expect(optionsProblem({ ...ok, permissions: restricted })).toBe('restrictions-need-owner');
    expect(
      optionsProblem({ ...ok, ownerPassword: 'owner', permissions: restricted }),
    ).toBeUndefined();
  });
});

describe('encryptArguments', () => {
  it('writes AES-256 with every right spelled out', () => {
    expect(encryptArguments('/in', '/out', 'open', 'owner', ALL_ALLOWED)).toEqual([
      '/in',
      '--encrypt',
      '--user-password=open',
      '--owner-password=owner',
      '--bits=256',
      '--print=full',
      '--extract=y',
      '--modify-other=y',
      '--annotate=y',
      '--form=y',
      '--assemble=y',
      '--',
      '/out',
    ]);
  });

  it('turns each withheld right into its own flag', () => {
    const args = encryptArguments('/in', '/out', '', 'owner', {
      print: 'none',
      copy: false,
      edit: false,
      annotate: false,
      assemble: false,
    });
    expect(args.slice(2, 5)).toEqual(['--user-password=', '--owner-password=owner', '--bits=256']);
    expect(args.slice(5, 11)).toEqual([
      '--print=none',
      '--extract=n',
      '--modify-other=n',
      '--annotate=n',
      '--form=n',
      '--assemble=n',
    ]);
    expect(encryptArguments('/in', '/out', 'o', 'w', { ...ALL_ALLOWED, print: 'low' })[5]).toBe(
      '--print=low',
    );
  });

  it('writes every password as the value of an option, so none can be read as an option or an argument file', () => {
    for (const password of ['-x', '--bits=40', '@/input.pdf', '@', '-', '--']) {
      const args = encryptArguments('/in', '/out', password, `${password}2`, ALL_ALLOWED);
      expect(args.filter((arg) => !arg.startsWith('--') && !arg.startsWith('/'))).toEqual([]);
      expect(args).toContain(`--user-password=${password}`);
      expect(args).toContain(`--owner-password=${password}2`);
      expect(args.filter((arg) => arg === '--bits=256')).toHaveLength(1);
    }
  });

  it('writes the passwords in their stored spelling', () => {
    const args = encryptArguments('/in', '/out', 'ｐａｓｓ', 'ｏｗｎｅｒ', ALL_ALLOWED);
    expect(args.slice(2, 4)).toEqual(['--user-password=pass', '--owner-password=owner']);
  });
});
