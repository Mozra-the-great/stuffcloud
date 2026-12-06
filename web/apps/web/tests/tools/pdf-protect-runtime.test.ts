import type * as Tools from '@stuffcloud/tools';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import {
  inspectProtection,
  prepareEngine,
  protectFile,
  unlockFile,
  type ProtectRunner,
} from '../../src/tools/pdf-protect/client.ts';
import { optionsProblemText, protectIssueText } from '../../src/tools/pdf-protect/issues.ts';
import { protectedName, unlockedName } from '../../src/tools/pdf-protect/names.ts';
import { ALL_ALLOWED } from '../../src/tools/pdf-protect/options.ts';
import { createProtectTask, isProtectInput, transferOf } from '../../src/tools/pdf-protect/task.ts';
import type {
  ProtectInputMessage,
  ProtectIssue,
  ProtectOptions,
  ProtectOutputMessage,
} from '../../src/tools/pdf-protect/types.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { realEngine } from '../qpdf-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

const blob = new Blob(['x']);
const options: ProtectOptions = {
  openPassword: 'open',
  ownerPassword: '',
  permissions: ALL_ALLOWED,
};

beforeEach(() => {
  i18n.setLocale('en');
});

describe('isProtectInput', () => {
  it('takes the four jobs', () => {
    expect(isProtectInput({ kind: 'prepare' })).toBe(true);
    expect(isProtectInput({ kind: 'inspect', file: blob })).toBe(true);
    expect(isProtectInput({ kind: 'protect', file: blob, options })).toBe(true);
    expect(isProtectInput({ kind: 'unlock', file: blob, password: '' })).toBe(true);
    expect(isProtectInput({ kind: 'unlock', file: blob, password: 'pw' })).toBe(true);
  });

  it('takes a protect job with only an owner password, and with restrictions when there is one', () => {
    const owner = {
      openPassword: '',
      ownerPassword: 'o',
      permissions: { ...ALL_ALLOWED, copy: false },
    };
    expect(isProtectInput({ kind: 'protect', file: blob, options: owner })).toBe(true);
  });

  it('refuses everything else', () => {
    const refused: unknown[] = [
      undefined,
      null,
      'job',
      42,
      {},
      { kind: 'other' },
      { kind: 'inspect' },
      { kind: 'inspect', file: 'file' },
      { kind: 'protect', file: blob },
      { kind: 'protect', options },
      { kind: 'protect', file: 'file', options },
      { kind: 'protect', file: blob, options: null },
      { kind: 'protect', file: blob, options: 'x' },
      { kind: 'protect', file: blob, options: { ...options, openPassword: 1 } },
      { kind: 'protect', file: blob, options: { ...options, ownerPassword: undefined } },
      { kind: 'protect', file: blob, options: { ...options, permissions: undefined } },
      { kind: 'protect', file: blob, options: { ...options, permissions: 'all' } },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, print: 'maybe' } },
      },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, copy: 1 } },
      },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, edit: undefined } },
      },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, annotate: 'y' } },
      },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, assemble: null } },
      },
      // a message that would make the engine throw: no password, a line break, restrictions without an owner
      { kind: 'protect', file: blob, options: { ...options, openPassword: '' } },
      { kind: 'protect', file: blob, options: { ...options, openPassword: 'a\nb' } },
      {
        kind: 'protect',
        file: blob,
        options: { ...options, permissions: { ...ALL_ALLOWED, copy: false } },
      },
      {
        kind: 'protect',
        file: blob,
        options: { openPassword: '', ownerPassword: 'boss', permissions: ALL_ALLOWED },
      },
      { kind: 'unlock', file: blob },
      { kind: 'unlock', password: 'x' },
      { kind: 'unlock', file: 'file', password: 'x' },
      { kind: 'unlock', file: blob, password: 5 },
    ];
    for (const value of refused) {
      expect(isProtectInput(value), JSON.stringify(value)).toBe(false);
    }
  });
});

describe('createProtectTask', () => {
  const engine = realEngine();
  const task = createProtectTask(engine);

  it('prepares the engine and reports the download as a share of one step', async () => {
    const progress = vi.fn();
    const downloads: [number, number][] = [];
    const reporting = createProtectTask({
      ...engine,
      load: (onProgress) => {
        onProgress?.(50, 200);
        downloads.push([50, 200]);
        return engine.load(onProgress);
      },
    });
    expect(await reporting({ kind: 'prepare' }, { progress })).toEqual({
      kind: 'prepare',
      ok: true,
    });
    expect(progress).toHaveBeenCalledWith(0.25, 1);
  });

  it('says the engine failed when it cannot be loaded', async () => {
    const failing = createProtectTask({
      ...engine,
      load: () => Promise.reject(new Error('offline')),
    });
    expect(await failing({ kind: 'prepare' }, { progress: vi.fn() })).toEqual({
      kind: 'prepare',
      ok: false,
      issue: 'engine',
    });
  });

  it('runs inspect, protect and unlock', async () => {
    const progress = vi.fn();
    const file = new Blob([await makePdf(2)]);
    expect(await task({ kind: 'inspect', file }, { progress })).toEqual({
      kind: 'inspect',
      ok: true,
      protection: 'plain',
    });
    const protectedResult = await task({ kind: 'protect', file, options }, { progress });
    expect(protectedResult).toMatchObject({ kind: 'protect', ok: true });
    if (protectedResult.kind !== 'protect' || !protectedResult.ok) {
      throw new Error('setup');
    }
    const unlocked = await task(
      { kind: 'unlock', file: new Blob([protectedResult.bytes]), password: 'open' },
      { progress },
    );
    expect(unlocked).toMatchObject({ kind: 'unlock', ok: true });
    expect(progress).toHaveBeenCalled();
  });
});

describe('transferOf', () => {
  it('moves the bytes of a finished file and nothing else', () => {
    const bytes = new Uint8Array(4);
    expect(transferOf({ kind: 'protect', ok: true, bytes })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'unlock', ok: true, bytes })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'protect', ok: false, issue: 'broken' })).toEqual([]);
    expect(transferOf({ kind: 'unlock', ok: false, issue: 'broken' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, protection: 'plain' })).toEqual([]);
    expect(transferOf({ kind: 'prepare', ok: true })).toEqual([]);
  });
});

function scripted(output: ProtectOutputMessage): {
  runner: ProtectRunner;
  inputs: ProtectInputMessage[];
  progress: { completed: number; total: number }[];
} {
  const inputs: ProtectInputMessage[] = [];
  const progress: { completed: number; total: number }[] = [];
  return {
    inputs,
    progress,
    runner: {
      run: (input, runOptions) => {
        inputs.push(input);
        runOptions?.onProgress?.({ completed: 1, total: 4 });
        return Promise.resolve(output);
      },
      terminate: vi.fn(),
    },
  };
}

describe('the typed calls', () => {
  it('send the job and pass the progress on', async () => {
    const seen: [number, number][] = [];
    const onProgress = (done: number, steps: number): void => {
      seen.push([done, steps]);
    };
    const prepared = scripted({ kind: 'prepare', ok: true });
    expect(await prepareEngine(prepared.runner, { onProgress })).toEqual({
      kind: 'prepare',
      ok: true,
    });
    expect(prepared.inputs).toEqual([{ kind: 'prepare' }]);
    const inspected = scripted({ kind: 'inspect', ok: true, protection: 'password' });
    expect(await inspectProtection(inspected.runner, blob, { onProgress })).toMatchObject({
      protection: 'password',
    });
    expect(inspected.inputs).toEqual([{ kind: 'inspect', file: blob }]);
    const bytes = new Uint8Array(1);
    const protectedRun = scripted({ kind: 'protect', ok: true, bytes });
    expect(await protectFile(protectedRun.runner, blob, options, { onProgress })).toMatchObject({
      ok: true,
    });
    expect(protectedRun.inputs).toEqual([{ kind: 'protect', file: blob, options }]);
    const unlocked = scripted({ kind: 'unlock', ok: true, bytes });
    expect(await unlockFile(unlocked.runner, blob, 'pw', { onProgress })).toMatchObject({
      ok: true,
    });
    expect(unlocked.inputs).toEqual([{ kind: 'unlock', file: blob, password: 'pw' }]);
    expect(seen).toEqual([
      [1, 4],
      [1, 4],
      [1, 4],
      [1, 4],
    ]);
  });

  it('work without options, and hand the signal to the pool', async () => {
    const signal = new AbortController().signal;
    const runs: unknown[] = [];
    const runner: ProtectRunner = {
      run: (input, runOptions) => {
        runs.push(runOptions?.signal);
        return Promise.resolve(
          input.kind === 'prepare'
            ? { kind: 'prepare', ok: true }
            : { kind: 'inspect', ok: true, protection: 'plain' },
        );
      },
      terminate: vi.fn(),
    };
    await prepareEngine(runner);
    await inspectProtection(runner, blob, { signal });
    expect(runs).toEqual([undefined, signal]);
  });

  it('refuse an answer of the wrong kind', async () => {
    const wrong = (kind: ProtectOutputMessage['kind']): ProtectRunner => ({
      run: () =>
        Promise.resolve(
          kind === 'prepare'
            ? { kind: 'prepare', ok: true }
            : { kind: 'inspect', ok: true, protection: 'plain' },
        ),
      terminate: vi.fn(),
    });
    await expect(prepareEngine(wrong('inspect'))).rejects.toThrow(
      'prepare job with something else',
    );
    await expect(inspectProtection(wrong('prepare'), blob)).rejects.toThrow(
      'inspect job with something else',
    );
    await expect(protectFile(wrong('prepare'), blob, options)).rejects.toThrow(
      'protect job with something else',
    );
    await expect(unlockFile(wrong('prepare'), blob, 'x')).rejects.toThrow(
      'unlock job with something else',
    );
  });
});

describe('texts', () => {
  const issues: readonly ProtectIssue[] = [
    'broken',
    'too-large',
    'out-of-memory',
    'already-protected',
    'not-protected',
    'wrong-password',
    'owner-required',
    'unverified',
    'engine',
  ];

  it('says each issue in a sentence of its own, with the name of the file', () => {
    const texts = issues.map((issue) => protectIssueText(issue, 'a.pdf'));
    expect(new Set(texts).size).toBe(issues.length);
    expect(protectIssueText('broken', 'a.pdf')).toBe(
      'a.pdf could not be read: it is damaged or not a PDF.',
    );
    expect(protectIssueText('too-large', 'a.pdf')).toContain('400');
    expect(protectIssueText('wrong-password', 'a.pdf')).toBe('That password does not open a.pdf.');
    expect(protectIssueText('owner-required', 'a.pdf')).toContain('owner password');
    expect(protectIssueText('already-protected', 'a.pdf')).toContain('a.pdf');
    expect(protectIssueText('not-protected', 'a.pdf')).toContain('a.pdf');
    expect(protectIssueText('out-of-memory', 'a.pdf')).toContain('a.pdf');
    expect(protectIssueText('unverified', 'a.pdf')).toContain('Nothing was uploaded');
    expect(protectIssueText('engine', 'a.pdf')).toContain('Reload the page');
  });

  it('says each problem of the form in a sentence of its own, in both languages', () => {
    const problems = [
      'no-password',
      'open-password-invalid',
      'owner-password-invalid',
      'same-passwords',
      'restrictions-need-owner',
      'nothing-to-protect',
    ] as const;
    i18n.setLocale('en');
    const english = problems.map((problem) => optionsProblemText(problem));
    expect(english[0]).toBe('Enter a password to open the file, an owner password, or both.');
    expect(english[1]).toContain('127 bytes');
    expect(english[1]).toBe(english[2]);
    expect(new Set(english).size).toBe(5);
    expect(english[5]).toContain('withhold at least one right');
    i18n.setLocale('de');
    const german = problems.map((problem) => optionsProblemText(problem));
    expect(german[0]).toBe('Gib ein Passwort zum Öffnen, ein Besitzer-Passwort oder beides ein.');
    expect(german[1]).toContain('127 Byte');
    expect(protectIssueText('wrong-password', 'a.pdf')).toBe('Dieses Passwort öffnet a.pdf nicht.');
    i18n.setLocale('en');
  });

  it('names the new files after the old ones', () => {
    expect(protectedName('report.pdf')).toBe('report_protected.pdf');
    expect(unlockedName('report.PDF')).toBe('report_unlocked.pdf');
    expect(protectedName('a/b:c.pdf')).toBe('a_b_c_protected.pdf');
    expect(unlockedName('.pdf')).toBe('document_unlocked.pdf');
  });
});

describe('the worker and its pool', () => {
  const served: {
    handler: (input: unknown, context: unknown) => unknown;
    options: Record<string, unknown>;
  }[] = [];

  beforeEach(() => {
    served.length = 0;
    vi.resetModules();
    vi.doMock('@stuffcloud/tools', async (original) => ({
      ...(await original<typeof Tools>()),
      serveWorker: (
        handler: (input: unknown, context: unknown) => unknown,
        serveOptions: Record<string, unknown>,
      ) => {
        served.push({ handler, options: serveOptions });
      },
    }));
  });

  afterEach(() => {
    vi.doUnmock('@stuffcloud/tools');
    vi.unstubAllGlobals();
  });

  it('serves jobs from protect-worker with the guard and the transfer list, and a random owner password', async () => {
    await import('../../src/tools/pdf-protect/protect-worker.ts');
    expect(served).toHaveLength(1);
    const accepts = served[0]?.options['accepts'] as (value: unknown) => boolean;
    expect(accepts({ kind: 'prepare' })).toBe(true);
    expect(accepts({ kind: 'nope' })).toBe(false);
    const transfer = served[0]?.options['transfer'] as (output: unknown) => object[];
    const bytes = new Uint8Array(2);
    expect(transfer({ kind: 'protect', ok: true, bytes })).toEqual([bytes.buffer]);
  });

  it('runs its jobs with the engine of load.ts and the owner password of owner.ts', async () => {
    const engine = realEngine();
    const load = vi.fn(engine.load);
    const randomOwner = vi.fn(() => 'owner-from-the-worker');
    vi.doMock('../../src/tools/pdf-protect/load.ts', () => ({ loadQpdf: load }));
    vi.doMock('../../src/tools/pdf-protect/owner.ts', () => ({ randomOwner }));
    try {
      await import('../../src/tools/pdf-protect/protect-worker.ts');
      const run = served[0]?.handler as (input: unknown, context: unknown) => Promise<unknown>;
      const context = { progress: vi.fn() };
      expect(await run({ kind: 'prepare' }, context)).toEqual({ kind: 'prepare', ok: true });
      expect(load).toHaveBeenCalledTimes(1);
      const file = new Blob([await makePdf(1)]);
      const done = (await run({ kind: 'protect', file, options }, context)) as { ok: boolean };
      expect(done.ok).toBe(true);
      expect(randomOwner).toHaveBeenCalledTimes(1);
    } finally {
      vi.doUnmock('../../src/tools/pdf-protect/load.ts');
      vi.doUnmock('../../src/tools/pdf-protect/owner.ts');
    }
  });

  it('starts one worker from protect-worker.ts as a module', async () => {
    const created: { url: URL; options: WorkerOptions | undefined }[] = [];
    vi.stubGlobal(
      'Worker',
      class FakeWorker {
        readonly postMessage = vi.fn();
        readonly terminate = vi.fn();
        readonly addEventListener = vi.fn();
        constructor(url: URL, workerOptions?: WorkerOptions) {
          created.push({ url, options: workerOptions });
        }
      },
    );
    const { createProtectPool, POOL_SIZE } = await import('../../src/tools/pdf-protect/pool.ts');
    const pool = createProtectPool();
    for (let job = 0; job < 3; job += 1) {
      void pool.run({ kind: 'prepare' }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(1);
    expect(created).toHaveLength(1);
    expect(created[0]?.url.pathname.endsWith('/pdf-protect/protect-worker.ts')).toBe(true);
    expect(created[0]?.options).toEqual({ type: 'module' });
  });
});
