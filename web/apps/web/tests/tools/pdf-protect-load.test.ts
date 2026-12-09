import { createHash } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import {
  createQpdfLoader,
  locateInBlob,
  QPDF_WASM_BYTES,
  wrap,
  type LoaderDeps,
  type RawQpdf,
} from '../../src/tools/pdf-protect/load.ts';
import { makePdf } from '../pdf-fixtures.ts';
import { readRepoFile } from '../helpers.ts';
import { stubObjectUrls } from '../pdf-helpers.ts';
import { QPDF_WASM_PATH, qpdfWasmBytes, realEngine } from '../qpdf-helpers.ts';

// Every test starts its own copy of the 1.3 MB engine: a slow runner needs more than the default 5 s.
vi.setConfig({ testTimeout: 30_000 });

interface Fake {
  readonly raw: RawQpdf;
  readonly calls: string[][];
  /** Bytes the next run writes to the error output. */
  errorBytes: number[];
  created: number;
  preRun: ((module: RawQpdf) => void)[];
  streams:
    { output: (byte: number | null) => void; error: (byte: number | null) => void } | undefined;
}

function fake(): Fake {
  const state: Fake = {
    calls: [],
    errorBytes: [],
    created: 0,
    preRun: [],
    streams: undefined,
    raw: {
      callMain: (args) => {
        state.calls.push(args);
        for (const byte of state.errorBytes) {
          state.streams?.error(byte);
        }
        state.streams?.error(null);
        return 3;
      },
      FS: {
        writeFile: () => undefined,
        readFile: () => new Uint8Array(),
        init: (_input, output, error) => {
          state.streams = { output, error };
        },
      },
    },
  };
  return state;
}

function depsFor(state: Fake, fetchWasm: LoaderDeps['fetchWasm']): LoaderDeps {
  return {
    fetchWasm,
    locate: () => ({ url: 'blob:fake', release: () => undefined }),
    create: (options) => {
      state.created += 1;
      state.preRun = [...options.preRun];
      for (const hook of options.preRun) {
        hook(state.raw);
      }
      expect(options.noInitialRun).toBe(true);
      return Promise.resolve(state.raw);
    },
  };
}

describe('the pinned engine file', () => {
  it('has its row in THIRD-PARTY-ASSETS.md: the SHA-256 of the file, the package version and qpdf version', () => {
    const register = readRepoFile('docs/THIRD-PARTY-ASSETS.md');
    const row = register
      .split(String.fromCharCode(10))
      .find((line) => line.includes('`qpdf.wasm`'));
    expect(row, 'qpdf.wasm has no row in docs/THIRD-PARTY-ASSETS.md').toBeDefined();
    expect(row).toContain(createHash('sha256').update(qpdfWasmBytes()).digest('hex'));
    expect(row).toContain('@neslinesli93/qpdf-wasm@0.3.1');
    expect(row).toContain('qpdf 12.2.0');
    expect(row).toContain(String(QPDF_WASM_BYTES).replace(/(\d)(?=(\d{3})+$)/g, '$1 '));
    const manifest = JSON.parse(
      readFileSync(resolve(import.meta.dirname, '../../package.json'), 'utf8'),
    ) as {
      dependencies: Record<string, string>;
    };
    expect(manifest.dependencies['@neslinesli93/qpdf-wasm']).toBe('0.3.1');
  });

  it('is exactly as large as the installed package ships it', () => {
    expect(QPDF_WASM_BYTES).toBe(statSync(QPDF_WASM_PATH).size);
  });

  it('is qpdf 12.2.0 (a new version of the package is a decision, not an accident)', () => {
    expect(Buffer.from(qpdfWasmBytes()).includes('12.2.0')).toBe(true);
  });
});

describe('createQpdfLoader', () => {
  it('downloads the engine once, reports the download and makes a fresh instance for every call', async () => {
    const state = fake();
    const bytes = new Uint8Array([1, 2, 3]);
    const fetchWasm = vi.fn((progress: (loaded: number, total: number) => void) => {
      progress(1, 3);
      progress(3, 3);
      return Promise.resolve(bytes);
    });
    const load = createQpdfLoader(depsFor(state, fetchWasm));
    const first = vi.fn();
    await load(first);
    expect(first.mock.calls).toEqual([
      [1, 3],
      [3, 3],
    ]);
    const second = vi.fn();
    await load(second);
    expect(second.mock.calls).toEqual([[1, 1]]);
    expect(fetchWasm).toHaveBeenCalledTimes(1);
    expect(state.created).toBe(2);
  });

  it('does not need a progress callback', async () => {
    const state = fake();
    const load = createQpdfLoader(
      depsFor(state, (progress) => {
        progress(1, 2);
        return Promise.resolve(new Uint8Array(1));
      }),
    );
    await load();
    await load();
    expect(state.created).toBe(2);
  });

  it('puts the downloaded bytes where the glue looks, tells the glue the address, and lets go of the place once the instance runs', async () => {
    const bytes = new Uint8Array([9, 8, 7]);
    const events: string[] = [];
    const located: Uint8Array[] = [];
    const state = fake();
    const load = createQpdfLoader({
      fetchWasm: () => Promise.resolve(bytes),
      locate: (given) => {
        located.push(given);
        events.push('locate');
        return {
          url: 'blob:here',
          release: () => {
            events.push('release');
          },
        };
      },
      create: (options) => {
        events.push(`create ${options.locateFile()}`);
        return Promise.resolve(state.raw);
      },
    });
    await load();
    expect(located).toEqual([bytes]);
    expect(events).toEqual(['locate', 'create blob:here', 'release']);
  });

  it('lets go of the place also when the instance cannot be made', async () => {
    const release = vi.fn();
    const load = createQpdfLoader({
      fetchWasm: () => Promise.resolve(new Uint8Array(1)),
      locate: () => ({ url: 'blob:here', release }),
      create: () => Promise.reject(new Error('Aborted(CompileError)')),
    });
    await expect(load()).rejects.toThrow('Aborted(CompileError)');
    expect(release).toHaveBeenCalledTimes(1);
  });

  it('puts the bytes behind a blob address of the worker, typed as WebAssembly, and revokes it', () => {
    const urls = stubObjectUrls();
    const place = locateInBlob(new Uint8Array([0, 97, 115, 109]));
    expect(place.url).toBe('blob:test/1');
    expect(urls.created).toHaveLength(1);
    expect(urls.created[0]?.type).toBe('application/wasm');
    expect(urls.created[0]?.size).toBe(4);
    expect(urls.revoked).toEqual([]);
    place.release();
    expect(urls.revoked).toEqual(['blob:test/1']);
  });

  it('forgets a failed download, so the next call tries again and nobody keeps the failure', async () => {
    const state = fake();
    const fetchWasm = vi
      .fn<LoaderDeps['fetchWasm']>()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValue(new Uint8Array(1));
    const load = createQpdfLoader(depsFor(state, fetchWasm));
    await expect(load()).rejects.toThrow('offline');
    await expect(load()).resolves.toBeDefined();
    expect(fetchWasm).toHaveBeenCalledTimes(2);
    await load();
    expect(fetchWasm).toHaveBeenCalledTimes(2);
  });

  it('shares one download between calls that start together', async () => {
    const state = fake();
    let release: (bytes: Uint8Array<ArrayBuffer>) => void = () => undefined;
    const fetchWasm = vi.fn(
      () =>
        new Promise<Uint8Array<ArrayBuffer>>((resolve) => {
          release = resolve;
        }),
    );
    const load = createQpdfLoader(depsFor(state, fetchWasm));
    const a = load();
    const b = load();
    release(new Uint8Array(1));
    await Promise.all([a, b]);
    expect(fetchWasm).toHaveBeenCalledTimes(1);
    expect(state.created).toBe(2);
  });

  it('opens the standard streams itself: the error output is collected, the normal output is dropped', async () => {
    const state = fake();
    const load = createQpdfLoader(depsFor(state, () => Promise.resolve(new Uint8Array(1))));
    const module = await load();
    expect(state.preRun).toHaveLength(1);
    state.errorBytes = Array.from(new TextEncoder().encode('oops: invalid password'));
    const run = module.run(['--check', '/a.pdf']);
    expect(run).toEqual({ status: 3, errors: 'oops: invalid password' });
    state.streams?.output(65);
    state.streams?.output(null);
    expect(module.run([]).errors).toBe('oops: invalid password');
  });
});

describe('wrap', () => {
  it('runs with a copy of the arguments, since callMain puts the program name in front of its array', () => {
    const seen: string[][] = [];
    const raw: RawQpdf = {
      callMain: (args) => {
        args.unshift('qpdf');
        seen.push(args);
        return 0;
      },
      FS: { writeFile: () => undefined, readFile: () => new Uint8Array(), init: () => undefined },
    };
    const args = ['--check', '/a.pdf'];
    expect(wrap(raw, []).run(args).status).toBe(0);
    expect(args).toEqual(['--check', '/a.pdf']);
    expect(seen).toEqual([['qpdf', '--check', '/a.pdf']]);
  });

  it('clears the collected errors before each run and decodes UTF-8 (negative bytes are the high half)', () => {
    const errors: number[] = [];
    const raw: RawQpdf = {
      callMain: () => {
        errors.push(...new TextEncoder().encode('Fehler: Käse'));
        return 2;
      },
      FS: { writeFile: () => undefined, readFile: () => new Uint8Array(), init: () => undefined },
    };
    const module = wrap(raw, errors);
    errors.push(...Array.from(new TextEncoder().encode('old')));
    expect(module.run([])).toEqual({ status: 2, errors: 'Fehler: Käse' });
    expect(module.run([])).toEqual({ status: 2, errors: 'Fehler: Käse' });
  });

  it('passes the file system through', () => {
    const FS = { writeFile: vi.fn(), readFile: vi.fn(), init: vi.fn() };
    const module = wrap({ callMain: () => 0, FS }, []);
    module.FS.writeFile('/x', new Uint8Array(1));
    expect(FS.writeFile).toHaveBeenCalledWith('/x', new Uint8Array(1));
  });
});

describe('the real engine through the loader', () => {
  it('collects what qpdf says, and takes each byte of the error output once', async () => {
    const module = await realEngine().load();
    module.FS.writeFile('/in.pdf', await makePdf(1));
    const ok = module.run(['--check', '/in.pdf']);
    expect(ok.status).toBe(0);
    expect(ok.errors).toBe('');
    module.FS.writeFile('/junk.pdf', new TextEncoder().encode('junk'));
    const bad = module.run(['--check', '/junk.pdf']);
    expect(bad.status).toBe(2);
    expect(bad.errors).toContain("can't find PDF header");
    expect(module.run(['--check', '/in.pdf']).errors).toBe('');
  });
});
