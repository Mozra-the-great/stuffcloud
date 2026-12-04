import { describe, expect, it, vi } from 'vitest';
import {
  protectPdf,
  readEncryption,
  rightsMatch,
  unlockPdf,
} from '../../src/tools/pdf-protect/engine.ts';
import { ALL_ALLOWED } from '../../src/tools/pdf-protect/options.ts';
import type { ProtectOptions } from '../../src/tools/pdf-protect/types.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { realEngine, tamper } from '../qpdf-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

const none = (): void => undefined;
const base = realEngine();

/** The report of qpdf for a file with every right and the given matches. */
function report(
  change: Record<string, unknown> = {},
  capabilities: Record<string, unknown> = {},
  parameters: Record<string, unknown> = {},
): Record<string, unknown> {
  return {
    encrypt: {
      capabilities: {
        accessibility: true,
        extract: true,
        modify: true,
        modifyannotations: true,
        modifyassembly: true,
        modifyforms: true,
        modifyother: true,
        printhigh: true,
        printlow: true,
        ...capabilities,
      },
      encrypted: true,
      ownerpasswordmatched: false,
      userpasswordmatched: true,
      parameters: { R: 6, V: 5, method: 'AESv3', ...parameters },
      ...change,
    },
  };
}

describe('readEncryption', () => {
  it('reads the fields it needs', () => {
    expect(readEncryption(JSON.stringify(report()))).toEqual({
      encrypted: true,
      ownerMatched: false,
      userMatched: true,
      revision: 6,
      version: 5,
      method: 'AESv3',
      printHigh: true,
      printLow: true,
      extract: true,
      modifyOther: true,
      annotations: true,
      forms: true,
      assembly: true,
    });
  });

  it('reads each right from its own field', () => {
    const fields: readonly [string, string][] = [
      ['printhigh', 'printHigh'],
      ['printlow', 'printLow'],
      ['extract', 'extract'],
      ['modifyother', 'modifyOther'],
      ['modifyannotations', 'annotations'],
      ['modifyforms', 'forms'],
      ['modifyassembly', 'assembly'],
    ];
    for (const [json, name] of fields) {
      const found = readEncryption(JSON.stringify(report({}, { [json]: false })));
      expect(found, json).toMatchObject({ [name]: false });
      // the owner is never matched in this report, so exactly one more field is false
      expect(
        Object.values(found ?? {}).filter((value) => value === false),
        json,
      ).toHaveLength(2);
    }
  });

  it.each([
    ['not JSON', 'nope'],
    ['an empty document', ''],
    ['a number', '3'],
    ['null', 'null'],
    ['a list', '[]'],
    ['no encrypt section', '{}'],
    ['an encrypt section that is not an object', '{"encrypt": 1}'],
    [
      'no capabilities',
      JSON.stringify({ encrypt: { ...(report()['encrypt'] as object), capabilities: undefined } }),
    ],
    [
      'no parameters',
      JSON.stringify({ encrypt: { ...(report()['encrypt'] as object), parameters: undefined } }),
    ],
    [
      'capabilities of the wrong kind',
      JSON.stringify({ encrypt: { ...(report()['encrypt'] as object), capabilities: 'x' } }),
    ],
    [
      'parameters of the wrong kind',
      JSON.stringify({ encrypt: { ...(report()['encrypt'] as object), parameters: 'x' } }),
    ],
    ['a missing flag', JSON.stringify(report({ encrypted: undefined }))],
    ['a flag that is not a boolean', JSON.stringify(report({ ownerpasswordmatched: 'yes' }))],
    ['a missing user flag', JSON.stringify(report({ userpasswordmatched: undefined }))],
    ['a missing capability', JSON.stringify(report({}, { extract: undefined }))],
    ['a capability that is not a boolean', JSON.stringify(report({}, { printhigh: 1 }))],
    ['a revision that is not a number', JSON.stringify(report({}, {}, { R: '6' }))],
    ['a version that is not a number', JSON.stringify(report({}, {}, { V: '5' }))],
    ['a method that is not a string', JSON.stringify(report({}, {}, { method: 5 }))],
    ['a missing method', JSON.stringify(report({}, {}, { method: undefined }))],
  ])('refuses %s', (_name, text) => {
    expect(readEncryption(text)).toBeUndefined();
  });
});

describe('rightsMatch', () => {
  const read = readEncryption(JSON.stringify(report()));
  if (read === undefined) {
    throw new Error('the sample report cannot be read');
  }
  const found = read;

  it('is true when everything asked for is what the file says', () => {
    expect(rightsMatch(found, ALL_ALLOWED)).toBe(true);
    expect(rightsMatch({ ...found, printHigh: false }, { ...ALL_ALLOWED, print: 'low' })).toBe(
      true,
    );
    expect(
      rightsMatch(
        { ...found, printHigh: false, printLow: false },
        { ...ALL_ALLOWED, print: 'none' },
      ),
    ).toBe(true);
  });

  it.each([
    ['print high', { printHigh: false }],
    ['print low', { printLow: false }],
    ['copy', { extract: false }],
    ['edit', { modifyOther: false }],
    ['annotations', { annotations: false }],
    ['forms', { forms: false }],
    ['assembly', { assembly: false }],
  ])('is false when the file withholds %s that was asked for', (_name, change) => {
    expect(rightsMatch({ ...found, ...change }, ALL_ALLOWED)).toBe(false);
  });

  it('is false when the file allows what was withheld', () => {
    expect(rightsMatch(found, { ...ALL_ALLOWED, print: 'low' })).toBe(false);
    expect(rightsMatch(found, { ...ALL_ALLOWED, print: 'none' })).toBe(false);
    expect(rightsMatch({ ...found, printHigh: false }, { ...ALL_ALLOWED, print: 'none' })).toBe(
      false,
    );
    expect(rightsMatch(found, { ...ALL_ALLOWED, copy: false })).toBe(false);
    expect(rightsMatch(found, { ...ALL_ALLOWED, edit: false })).toBe(false);
    expect(rightsMatch(found, { ...ALL_ALLOWED, annotate: false })).toBe(false);
    expect(rightsMatch(found, { ...ALL_ALLOWED, assemble: false })).toBe(false);
  });

  it('wants the form right to follow the annotation right', () => {
    expect(rightsMatch({ ...found, forms: false }, { ...ALL_ALLOWED, annotate: false })).toBe(
      false,
    );
    expect(rightsMatch({ ...found, annotations: false }, { ...ALL_ALLOWED, annotate: false })).toBe(
      false,
    );
    expect(
      rightsMatch(
        { ...found, annotations: false, forms: false },
        { ...ALL_ALLOWED, annotate: false },
      ),
    ).toBe(true);
  });
});

const source = async (): Promise<Blob> => new Blob([await makePdf(2)]);
const open: ProtectOptions = { openPassword: 'open', ownerPassword: '', permissions: ALL_ALLOWED };
const ownerOnly: ProtectOptions = {
  openPassword: '',
  ownerPassword: 'owner',
  permissions: { ...ALL_ALLOWED, copy: false },
};

/** A rule that rewrites the report of qpdf (the file `/report.json` it was asked to write). */
function rewriteReport(
  change: (json: Record<string, unknown>) => Record<string, unknown>,
): ReturnType<typeof tamper> {
  return tamper(base, (args, result, module) => {
    if (args.includes('--json')) {
      const written = JSON.parse(
        new TextDecoder().decode(module.FS.readFile('/report.json')),
      ) as Record<string, unknown>;
      module.FS.writeFile(
        '/report.json',
        new TextEncoder().encode(JSON.stringify(change(written))),
      );
    }
    return result;
  });
}

function encrypt(json: Record<string, unknown>): Record<string, unknown> {
  return json['encrypt'] as Record<string, unknown>;
}

describe('protectPdf never gives out a file that fails its own check', () => {
  it('passes the check as it is', async () => {
    expect((await protectPdf(await source(), open, base, none)).ok).toBe(true);
    expect((await protectPdf(await source(), ownerOnly, base, none)).ok).toBe(true);
  });

  it('refuses a file that opens without a password when one was asked for', async () => {
    const engine = tamper(base, (args, result) =>
      args[0] === '--requires-password' &&
      args.at(-1) === '/output.pdf' &&
      !args.some((a) => a.startsWith('--password-file'))
        ? { status: 3, errors: '' }
        : result,
    );
    expect(await protectPdf(await source(), open, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });

  it('refuses an owner-only file that asks for a password to open', async () => {
    const engine = tamper(base, (args, result) =>
      args[0] === '--requires-password' &&
      args.at(-1) === '/output.pdf' &&
      !args.some((a) => a.startsWith('--password-file'))
        ? { status: 2, errors: 'x: /output.pdf: invalid password' }
        : result,
    );
    expect(await protectPdf(await source(), ownerOnly, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });

  it('refuses a file that the password does not open', async () => {
    const engine = tamper(base, (args, result) =>
      args[0] === '--requires-password' &&
      args.some((a) => a.startsWith('--password-file')) &&
      args.at(-1) === '/output.pdf'
        ? { status: 2, errors: 'x: /output.pdf: invalid password' }
        : result,
    );
    expect(await protectPdf(await source(), open, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });

  it('refuses a file whose report cannot be read, or says something else', async () => {
    const cases: readonly ((json: Record<string, unknown>) => Record<string, unknown>)[] = [
      () => ({}),
      (json) => ({ encrypt: { ...encrypt(json), encrypted: false } }),
      (json) => ({
        encrypt: {
          ...encrypt(json),
          parameters: { ...(encrypt(json)['parameters'] as object), V: 4 },
        },
      }),
      (json) => ({
        encrypt: {
          ...encrypt(json),
          parameters: { ...(encrypt(json)['parameters'] as object), R: 5 },
        },
      }),
      (json) => ({
        encrypt: {
          ...encrypt(json),
          parameters: { ...(encrypt(json)['parameters'] as object), method: 'AESv2' },
        },
      }),
      (json) => ({ encrypt: { ...encrypt(json), userpasswordmatched: false } }),
      (json) => ({
        encrypt: {
          ...encrypt(json),
          capabilities: { ...(encrypt(json)['capabilities'] as object), extract: false },
        },
      }),
    ];
    for (const change of cases) {
      expect(await protectPdf(await source(), open, rewriteReport(change), none)).toEqual({
        kind: 'protect',
        ok: false,
        issue: 'unverified',
      });
    }
  });

  it('wants the owner password to match for an owner-only file, and the user password for the others', async () => {
    const noOwner = rewriteReport((json) => ({
      encrypt: { ...encrypt(json), ownerpasswordmatched: false },
    }));
    expect(await protectPdf(await source(), ownerOnly, noOwner, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
    const onlyOwner = rewriteReport((json) => ({
      encrypt: { ...encrypt(json), ownerpasswordmatched: true, userpasswordmatched: false },
    }));
    expect((await protectPdf(await source(), ownerOnly, onlyOwner, none)).ok).toBe(true);
    expect(await protectPdf(await source(), open, onlyOwner, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
    const bothWrong = rewriteReport((json) => ({
      encrypt: { ...encrypt(json), ownerpasswordmatched: false, userpasswordmatched: true },
    }));
    expect((await protectPdf(await source(), open, bothWrong, none)).ok).toBe(true);
  });

  it('says the file is broken when qpdf cannot write it', async () => {
    const engine = tamper(base, (args) =>
      args.includes('--encrypt') ? { status: 2, errors: 'x: boom' } : undefined,
    );
    expect(await protectPdf(await source(), open, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'broken',
    });
  });

  it('takes a file qpdf wrote with warnings (status 3)', async () => {
    const engine = tamper(base, (args, result) =>
      args.includes('--encrypt') ? { ...result, status: 3 } : undefined,
    );
    expect((await protectPdf(await source(), open, engine, none)).ok).toBe(true);
  });
});

describe('protectPdf with both passwords checks the owner password as well', () => {
  const both: ProtectOptions = {
    openPassword: 'open',
    ownerPassword: 'owner',
    permissions: { ...ALL_ALLOWED, copy: false },
  };

  it('passes as it is, and is unlocked by the owner password only', async () => {
    const result = await protectPdf(await source(), both, base, none);
    expect(result.ok).toBe(true);
  });

  it('refuses a file whose owner password does not open it', async () => {
    const engine = tamper(base, (args, result, module) => {
      const asked = args.some((arg) => arg.startsWith('--password-file'));
      const password = asked ? new TextDecoder().decode(module.FS.readFile('/password')) : '';
      return args[0] === '--requires-password' && password === 'owner'
        ? { status: 2, errors: 'x: /output.pdf: invalid password' }
        : result;
    });
    expect(await protectPdf(await source(), both, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });

  it('refuses a file where the owner password does not hold the owner rights', async () => {
    let lastPassword = '';
    const engine = tamper(base, (args, result, module) => {
      if (args.some((a) => a.startsWith('--password-file'))) {
        lastPassword = new TextDecoder().decode(module.FS.readFile('/password'));
      }
      if (args.includes('--json') && lastPassword === 'owner') {
        const written = JSON.parse(
          new TextDecoder().decode(module.FS.readFile('/report.json')),
        ) as Record<string, unknown>;
        module.FS.writeFile(
          '/report.json',
          new TextEncoder().encode(
            JSON.stringify({ encrypt: { ...encrypt(written), ownerpasswordmatched: false } }),
          ),
        );
      }
      return result;
    });
    expect(await protectPdf(await source(), both, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });
});

describe('unlockPdf never gives out a file that still asks for a password', () => {
  async function locked(): Promise<Blob> {
    const result = await protectPdf(await source(), open, base, none);
    if (!result.ok) {
      throw new Error('setup');
    }
    return new Blob([result.bytes]);
  }

  it('refuses a result that is still encrypted', async () => {
    const engine = tamper(base, (args, result) =>
      args[0] === '--requires-password' && args.at(-1) === '/output.pdf'
        ? { status: 3, errors: '' }
        : result,
    );
    expect(await unlockPdf(await locked(), 'open', engine, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'unverified',
    });
  });

  it('calls a file broken when qpdf cannot write the copy, or cannot report on it', async () => {
    const cannotWrite = tamper(base, (args) =>
      args.includes('--decrypt') ? { status: 2, errors: 'x' } : undefined,
    );
    expect(await unlockPdf(await locked(), 'open', cannotWrite, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'broken',
    });
    const noReport = tamper(base, (args) =>
      args.includes('--json') ? { status: 2, errors: 'x' } : undefined,
    );
    expect(await unlockPdf(await locked(), 'open', noReport, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'broken',
    });
    const garbled = rewriteReport(() => ({}));
    expect(await unlockPdf(await locked(), 'open', garbled, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'broken',
    });
  });

  it('takes a copy qpdf wrote with warnings (status 3)', async () => {
    const engine = tamper(base, (args, result) =>
      args.includes('--decrypt') ? { ...result, status: 3 } : undefined,
    );
    expect((await unlockPdf(await locked(), 'open', engine, none)).ok).toBe(true);
  });

  it('lifts nothing when the owner matched flag is the only thing missing', async () => {
    const restricted = await protectPdf(await source(), { ...ownerOnly }, base, none);
    if (!restricted.ok) {
      throw new Error('setup');
    }
    const blob = new Blob([restricted.bytes]);
    const claimsOwner = rewriteReport((json) => ({
      encrypt: { ...encrypt(json), ownerpasswordmatched: true },
    }));
    expect((await unlockPdf(blob, '', claimsOwner, none)).ok).toBe(true);
    expect(await unlockPdf(blob, '', base, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'owner-required',
    });
  });
});
