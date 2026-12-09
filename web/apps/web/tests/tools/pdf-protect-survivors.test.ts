import { beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import {
  classify,
  inspectPdf,
  protectPdf,
  unlockPdf,
  type EngineDeps,
} from '../../src/tools/pdf-protect/engine.ts';
import { optionsProblemText } from '../../src/tools/pdf-protect/issues.ts';
import { ALL_ALLOWED } from '../../src/tools/pdf-protect/options.ts';
import { isProtectInput } from '../../src/tools/pdf-protect/task.ts';
import type { ProtectOptions } from '../../src/tools/pdf-protect/types.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { realEngine, recorder, tamper } from '../qpdf-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

const none = (): void => undefined;
const base = realEngine();
const plain = async (): Promise<Blob> => new Blob([await makePdf(2)]);
const open: ProtectOptions = { openPassword: 'open', ownerPassword: '', permissions: ALL_ALLOWED };
const both: ProtectOptions = {
  openPassword: 'open',
  ownerPassword: 'owner',
  permissions: { ...ALL_ALLOWED, copy: false },
};

async function protectedWith(options: ProtectOptions): Promise<Blob> {
  const result = await protectPdf(await plain(), options, base, none);
  if (!result.ok) {
    throw new Error('setup');
  }
  return new Blob([result.bytes]);
}

/** The real engine that records the paths written into its file system. */
function watching(engine: EngineDeps): { readonly deps: EngineDeps; readonly writes: string[] } {
  const writes: string[] = [];
  return {
    writes,
    deps: {
      ...engine,
      load: async (onProgress) => {
        const real = await engine.load(onProgress);
        return {
          run: real.run,
          FS: {
            readFile: real.FS.readFile,
            writeFile: (path, data) => {
              writes.push(path);
              real.FS.writeFile(path, data);
            },
          },
        };
      },
    },
  };
}

/** The real engine whose password file is empty again after every run: a run must be given its own password. */
function consumingPasswords(engine: EngineDeps): EngineDeps {
  return tamper(engine, (_args, _result, module) => {
    module.FS.writeFile('/password', new Uint8Array());
    return undefined;
  });
}

/** The real engine that rewrites the report of qpdf (`/report.json`) when `when` says so. */
function rewriting(
  change: (encrypt: Record<string, unknown>) => Record<string, unknown>,
  when: (password: string) => boolean = () => true,
): EngineDeps {
  let password = '';
  return tamper(base, (args, _result, module) => {
    if (args.some((arg) => arg.startsWith('--password-file'))) {
      password = new TextDecoder().decode(module.FS.readFile('/password'));
    }
    if (args.includes('--json') && when(password)) {
      const written = JSON.parse(new TextDecoder().decode(module.FS.readFile('/report.json'))) as {
        encrypt: Record<string, unknown>;
      };
      module.FS.writeFile(
        '/report.json',
        new TextEncoder().encode(JSON.stringify({ encrypt: change(written.encrypt) })),
      );
    }
    return undefined;
  });
}

function withCapabilities(change: Record<string, boolean>) {
  return (encrypt: Record<string, unknown>): Record<string, unknown> => ({
    ...encrypt,
    capabilities: { ...(encrypt['capabilities'] as Record<string, unknown>), ...change },
  });
}

beforeEach(() => {
  i18n.setLocale('en');
});

describe('classify', () => {
  it('does not read what is no text and no object with a message', () => {
    expect(classify(Symbol('allocation'))).toBe('engine');
    expect(classify(42)).toBe('engine');
  });
});

describe('a run is given its own password', () => {
  it('writes no password file when there is no password to give', async () => {
    const watched = watching(base);
    expect(await inspectPdf(await plain(), watched.deps, none)).toMatchObject({
      ok: true,
      protection: 'plain',
    });
    expect(watched.writes).toEqual(['/input.pdf']);
  });

  it('writes the password file before it asks for the report, and again before it decrypts', async () => {
    const engine = consumingPasswords(base);
    for (const options of [open, both, { ...both, openPassword: '' }]) {
      const result = await protectPdf(await plain(), options, engine, none);
      expect(result.ok, JSON.stringify(options)).toBe(true);
    }
    const locked = await protectedWith(open);
    expect((await unlockPdf(locked, 'open', engine, none)).ok).toBe(true);
    const restricted = await protectedWith(both);
    expect((await unlockPdf(restricted, 'owner', engine, none)).ok).toBe(true);
  });
});

describe('what qpdf says about a file with no password in the way', () => {
  it('takes exit status 0 of --requires-password as "needs a password" even without a word about it', async () => {
    const engine = tamper(base, (args, result) =>
      args[0] === '--requires-password' && args.at(-1) === '/input.pdf'
        ? { ...result, status: 0, errors: '' }
        : undefined,
    );
    expect(await inspectPdf(await plain(), engine, none)).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'password',
    });
  });
});

describe('the progress of the engine download', () => {
  it('is reported as a fraction of the first step, and the first step ends when the file is in memory', async () => {
    const engine: EngineDeps = {
      ...base,
      load: (onProgress) => {
        onProgress?.(25, 100);
        return base.load();
      },
    };
    const { steps, progress } = recorder();
    await inspectPdf(await plain(), engine, progress);
    expect(steps).toEqual([
      [0.25, 2],
      [1, 2],
      [2, 2],
    ]);
  });
});

describe('unlockPdf and the rights of the file', () => {
  it('lifts a withheld right, however little of it is withheld, with the open password', async () => {
    for (const print of ['low', 'none'] as const) {
      const restricted = await protectedWith({
        ...both,
        permissions: { ...ALL_ALLOWED, print },
      });
      const result = await unlockPdf(restricted, 'open', base, none);
      expect(result.ok, print).toBe(true);
    }
  });

  it('does not ask qpdf for the rights of the file: what they are does not change what is written', async () => {
    const asked: (readonly string[])[] = [];
    const engine = tamper(base, (args) => {
      asked.push(args);
      return undefined;
    });
    expect((await unlockPdf(await protectedWith(both), 'open', engine, none)).ok).toBe(true);
    expect(asked.some((args) => args.includes('--json'))).toBe(false);
  });

  it('writes no password file for a file that opens freely, even when a password was typed', async () => {
    const watched = watching(base);
    const freely = await protectedWith({ ...both, openPassword: '' });
    expect((await unlockPdf(freely, 'typed anyway', watched.deps, none)).ok).toBe(true);
    expect(watched.writes).toEqual(['/input.pdf']);
  });

  it('does not decrypt a file qpdf cannot check, even when the file is not encrypted', async () => {
    const unreadable = tamper(base, (args, result) =>
      args[0] === '--check' && args.at(-1) === '/input.pdf' ? { ...result, status: 2 } : undefined,
    );
    expect(await unlockPdf(await plain(), '', unreadable, none)).toEqual({
      kind: 'unlock',
      ok: false,
      issue: 'broken',
    });
  });

  it('gives qpdf the password for a file that asks for one and none for a file that opens freely', async () => {
    const decrypts: (readonly string[])[] = [];
    const engine = tamper(base, (args) => {
      if (args.includes('--decrypt')) {
        decrypts.push(args);
      }
      return undefined;
    });
    expect((await unlockPdf(await protectedWith(both), 'open', engine, none)).ok).toBe(true);
    expect(decrypts.at(-1)).toEqual([
      '--decrypt',
      '--password-file=/password',
      '/input.pdf',
      '/output.pdf',
    ]);
    const freely = await protectedWith({ ...both, openPassword: '' });
    expect((await unlockPdf(freely, 'typed anyway', engine, none)).ok).toBe(true);
    expect(decrypts.at(-1)).toEqual(['--decrypt', '/input.pdf', '/output.pdf']);
  });
});

describe('protectPdf with both passwords, and a report that does not hold', () => {
  it('refuses a file whose rights are not the chosen ones even when the owner password opens it', async () => {
    const engine = rewriting(withCapabilities({ extract: true }));
    expect(await protectPdf(await plain(), both, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });

  it('refuses a file when the report of the owner password cannot be written', async () => {
    let password = '';
    const engine = tamper(base, (args, _result, module) => {
      if (args.some((arg) => arg.startsWith('--password-file'))) {
        password = new TextDecoder().decode(module.FS.readFile('/password'));
      }
      return args.includes('--json') && password === 'owner'
        ? { status: 2, errors: 'x: boom' }
        : undefined;
    });
    expect(await protectPdf(await plain(), both, engine, none)).toEqual({
      kind: 'protect',
      ok: false,
      issue: 'unverified',
    });
  });
});

describe('isProtectInput and each right', () => {
  it('wants every one of the five rights to have its type', () => {
    const blob = new Blob(['x']);
    for (const name of ['copy', 'edit', 'annotate', 'assemble']) {
      for (const wrong of ['yes', 1, undefined, null]) {
        const permissions = { ...ALL_ALLOWED, [name]: wrong };
        expect(
          isProtectInput({
            kind: 'protect',
            file: blob,
            options: { openPassword: 'open', ownerPassword: '', permissions },
          }),
          `${name} ${String(wrong)}`,
        ).toBe(false);
      }
    }
  });
});

describe('the text of each problem of the form', () => {
  it('has its own sentence for a restriction without an owner password', () => {
    expect(optionsProblemText('restrictions-need-owner')).toBe(
      'Restrictions need an owner password.',
    );
  });
});
