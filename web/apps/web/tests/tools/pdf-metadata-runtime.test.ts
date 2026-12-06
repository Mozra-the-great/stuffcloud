import type * as Tools from '@stuffcloud/tools';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  editFile,
  readFile,
  stripFile,
  type MetadataRunner,
} from '../../src/tools/pdf-metadata/client.ts';
import { isMetadataInput, runMetadataTask, transferOf } from '../../src/tools/pdf-metadata/task.ts';
import {
  FIELD_NAMES,
  MAX_FIELD_CHARS,
  type Fields,
  type MetadataInput,
  type MetadataOutput,
} from '../../src/tools/pdf-metadata/types.ts';
import { makeDescribedPdf } from '../metadata-fixtures.ts';

const blob = new Blob(['x']);
const fields: Fields = {
  title: 'T',
  author: 'A',
  subject: 'S',
  keywords: 'K',
  creator: 'C',
  producer: 'P',
};

describe('isMetadataInput', () => {
  it('takes the three jobs', () => {
    expect(isMetadataInput({ kind: 'read', file: blob })).toBe(true);
    expect(isMetadataInput({ kind: 'strip', file: blob })).toBe(true);
    expect(isMetadataInput({ kind: 'edit', file: blob, fields })).toBe(true);
  });

  it('takes fields of exactly the longest allowed text, counted in characters, and empty ones', () => {
    const longest = '😀'.repeat(MAX_FIELD_CHARS);
    expect(
      isMetadataInput({ kind: 'edit', file: blob, fields: { ...fields, title: longest } }),
    ).toBe(true);
    expect(
      isMetadataInput({ kind: 'edit', file: blob, fields: { ...fields, title: `${longest}a` } }),
    ).toBe(false);
    expect(
      isMetadataInput({
        kind: 'edit',
        file: blob,
        fields: { title: '', author: '', subject: '', keywords: '', creator: '', producer: '' },
      }),
    ).toBe(true);
  });

  it('refuses everything else, and each field on its own', () => {
    const refused: unknown[] = [
      undefined,
      null,
      'job',
      42,
      {},
      { kind: 'other', file: blob },
      { kind: 'read' },
      { kind: 'read', file: 'file' },
      { kind: 'strip', file: 'file' },
      { kind: 'edit', file: blob },
      { kind: 'edit', file: blob, fields: null },
      { kind: 'edit', file: blob, fields: 'x' },
      { kind: 'edit', fields },
    ];
    for (const name of FIELD_NAMES) {
      refused.push({ kind: 'edit', file: blob, fields: { ...fields, [name]: 5 } });
      refused.push({ kind: 'edit', file: blob, fields: { ...fields, [name]: undefined } });
      refused.push({
        kind: 'edit',
        file: blob,
        fields: { ...fields, [name]: 'x'.repeat(MAX_FIELD_CHARS + 1) },
      });
    }
    for (const value of refused) {
      expect(isMetadataInput(value), JSON.stringify(value)).toBe(false);
    }
  });
});

describe('runMetadataTask', () => {
  it('runs each job and reports the one step', async () => {
    const progress = vi.fn();
    const file = new Blob([await makeDescribedPdf()]);
    expect(await runMetadataTask({ kind: 'read', file }, { progress })).toMatchObject({
      kind: 'read',
      ok: true,
    });
    expect(await runMetadataTask({ kind: 'edit', file, fields }, { progress })).toMatchObject({
      kind: 'edit',
      ok: true,
    });
    expect(await runMetadataTask({ kind: 'strip', file }, { progress })).toMatchObject({
      kind: 'strip',
      ok: true,
    });
    expect(progress.mock.calls).toEqual([
      [1, 1],
      [1, 1],
      [1, 1],
    ]);
  });
});

describe('transferOf', () => {
  it('moves the bytes of a finished file and nothing else', () => {
    const bytes = new Uint8Array(3);
    expect(transferOf({ kind: 'edit', ok: true, bytes })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'strip', ok: true, bytes })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'edit', ok: false, issue: 'broken' })).toEqual([]);
    expect(transferOf({ kind: 'strip', ok: false, issue: 'broken' })).toEqual([]);
    expect(transferOf({ kind: 'read', ok: false, issue: 'broken' })).toEqual([]);
    const report = {
      pageCount: 1,
      fields,
      created: undefined,
      modified: undefined,
      other: [],
      xmp: undefined,
      privateData: 0,
      hasId: false,
      signed: false,
    };
    expect(transferOf({ kind: 'read', ok: true, report })).toEqual([]);
  });
});

function scripted(output: MetadataOutput): {
  runner: MetadataRunner;
  inputs: MetadataInput[];
  signals: unknown[];
} {
  const inputs: MetadataInput[] = [];
  const signals: unknown[] = [];
  return {
    inputs,
    signals,
    runner: {
      run: (input, options) => {
        inputs.push(input);
        signals.push(options?.signal);
        return Promise.resolve(output);
      },
      terminate: vi.fn(),
    },
  };
}

describe('the typed calls', () => {
  it('send the job and hand the signal on', async () => {
    const signal = new AbortController().signal;
    const bytes = new Uint8Array(1);
    const read = scripted({ kind: 'read', ok: false, issue: 'broken' });
    expect(await readFile(read.runner, blob, { signal })).toEqual({
      kind: 'read',
      ok: false,
      issue: 'broken',
    });
    expect(read.inputs).toEqual([{ kind: 'read', file: blob }]);
    expect(read.signals).toEqual([signal]);
    const edit = scripted({ kind: 'edit', ok: true, bytes });
    expect(await editFile(edit.runner, blob, fields, { signal })).toMatchObject({ ok: true });
    expect(edit.inputs).toEqual([{ kind: 'edit', file: blob, fields }]);
    expect(edit.signals).toEqual([signal]);
    const strip = scripted({ kind: 'strip', ok: true, bytes });
    expect(await stripFile(strip.runner, blob, { signal })).toMatchObject({ ok: true });
    expect(strip.inputs).toEqual([{ kind: 'strip', file: blob }]);
    expect(strip.signals).toEqual([signal]);
  });

  it('work without options', async () => {
    const read = scripted({ kind: 'read', ok: false, issue: 'broken' });
    await readFile(read.runner, blob);
    const edit = scripted({ kind: 'edit', ok: true, bytes: new Uint8Array(1) });
    await editFile(edit.runner, blob, fields);
    const strip = scripted({ kind: 'strip', ok: true, bytes: new Uint8Array(1) });
    await stripFile(strip.runner, blob);
    expect([read.signals, edit.signals, strip.signals]).toEqual([
      [undefined],
      [undefined],
      [undefined],
    ]);
  });

  it('refuse an answer of the wrong kind', async () => {
    const wrong = scripted({ kind: 'read', ok: false, issue: 'broken' }).runner;
    await expect(editFile(wrong, blob, fields)).rejects.toThrow('edit job with something else');
    await expect(stripFile(wrong, blob)).rejects.toThrow('strip job with something else');
    const other = scripted({ kind: 'edit', ok: false, issue: 'broken' }).runner;
    await expect(readFile(other, blob)).rejects.toThrow('read job with something else');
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

  it('serves jobs from metadata-worker with the guard and the transfer list', async () => {
    await import('../../src/tools/pdf-metadata/metadata-worker.ts');
    expect(served).toHaveLength(1);
    const accepts = served[0]?.options['accepts'] as (value: unknown) => boolean;
    expect(accepts({ kind: 'read', file: blob })).toBe(true);
    expect(accepts({ kind: 'nope' })).toBe(false);
    const transfer = served[0]?.options['transfer'] as (output: unknown) => object[];
    const bytes = new Uint8Array(2);
    expect(transfer({ kind: 'edit', ok: true, bytes })).toEqual([bytes.buffer]);
    const output = await served[0]?.handler(
      { kind: 'read', file: new Blob([await makeDescribedPdf()]) },
      { progress: vi.fn() },
    );
    expect(output).toMatchObject({ kind: 'read', ok: true });
  });

  it('starts one worker from metadata-worker.ts as a module', async () => {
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
    const { createMetadataPool, POOL_SIZE } = await import('../../src/tools/pdf-metadata/pool.ts');
    const pool = createMetadataPool();
    for (let job = 0; job < 3; job += 1) {
      void pool.run({ kind: 'read', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(1);
    expect(created).toHaveLength(1);
    expect(created[0]?.url.pathname.endsWith('/pdf-metadata/metadata-worker.ts')).toBe(true);
    expect(created[0]?.options).toEqual({ type: 'module' });
  });
});
