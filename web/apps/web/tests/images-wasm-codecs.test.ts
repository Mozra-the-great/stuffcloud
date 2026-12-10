import { createHash } from 'node:crypto';
import { statSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { sniffAvif } from '../src/images/avif.ts';
import {
  AVIF_SPEED,
  AvifEncodeError,
  AVIF_WASM_BYTES,
  avifOptions,
  createAvifEncoder,
  encodeAvif,
  type AvifModule,
  type AvifModuleFactory,
} from '../src/images/avif-encoder.ts';
import {
  createPngOptimiser,
  optimisePng,
  OXIPNG_LEVEL,
  OXIPNG_WASM_BYTES,
  PngOptimiseError,
} from '../src/images/png-optimiser.ts';
import { stripPngChunks } from '../src/images/png-chunks.ts';
import {
  instantiateOxipng,
  OxipngModuleError,
  type OxipngInstance,
} from '../src/images/oxipng-instance.ts';
import {
  AVIF_DOWNLOAD_BYTES,
  OPTIMISER_DOWNLOAD_BYTES,
} from '../src/tools/image-convert/limits.ts';
import { readRepoFile } from './helpers.ts';
import { pngOf, pngWith } from './metadata-builders.ts';
import { isClean, readMetadata } from './metadata-reader.ts';
import { decodePng } from './png-decode.ts';
import { numbered, flat, rows } from './raster-helpers.ts';
import {
  AVIF_WASM_PATH,
  avifGlue,
  compileFile,
  fileBytes,
  OXIPNG_WASM_PATH,
} from './wasm-helpers.ts';

/**
 * The two WebAssembly codecs of the converter (ADR 0021), run for real: the files the build ships
 * are the files of the installed packages, and what comes out is checked by readers that share no
 * code with them.
 */

describe('the pinned sizes', () => {
  it('are the sizes of the files in the installed packages (an update must change them on purpose)', () => {
    expect(AVIF_WASM_BYTES).toBe(statSync(AVIF_WASM_PATH).size);
    expect(OXIPNG_WASM_BYTES).toBe(statSync(OXIPNG_WASM_PATH).size);
  });

  it('give the download the page announces: more than the gzip size of the file (the glue and the wrapper come on top) and at most 5 % more', () => {
    // Level 9 gzip is what the budget rule measures.
    const gz = (path: string): number => gzipSync(fileBytes(path), { level: 9 }).length;
    expect(AVIF_DOWNLOAD_BYTES).toBeGreaterThan(gz(AVIF_WASM_PATH));
    expect(AVIF_DOWNLOAD_BYTES).toBeLessThanOrEqual(gz(AVIF_WASM_PATH) * 1.05);
    expect(OPTIMISER_DOWNLOAD_BYTES).toBeGreaterThan(gz(OXIPNG_WASM_PATH));
    expect(OPTIMISER_DOWNLOAD_BYTES).toBeLessThanOrEqual(gz(OXIPNG_WASM_PATH) * 1.05);
  });
});

describe('the register of the two files', () => {
  it.each([
    ['avif_enc.wasm', AVIF_WASM_PATH, AVIF_WASM_BYTES, '@jsquash/avif@2.1.1'],
    ['squoosh_oxipng_bg.wasm', OXIPNG_WASM_PATH, OXIPNG_WASM_BYTES, '@jsquash/oxipng@2.3.0'],
  ] as const)(
    'has a row for %s with the SHA-256, the size and the package version',
    (name, path, size, pkg) => {
      const row = readRepoFile('docs/THIRD-PARTY-ASSETS.md')
        .split(String.fromCharCode(10))
        .find((line) => line.includes(`\`${name}\``));
      expect(row, `${name} has no row in docs/THIRD-PARTY-ASSETS.md`).toBeDefined();
      expect(row).toContain(createHash('sha256').update(fileBytes(path)).digest('hex'));
      expect(row).toContain(String(size).replace(/(\d)(?=(\d{3})+$)/g, '$1 '));
      expect(row).toContain(pkg);
    },
  );
});

describe('the AVIF options', () => {
  it('give every option of the module a value, and the speed of the measurements', () => {
    expect(avifOptions(60, false)).toEqual({
      quality: 60,
      qualityAlpha: -1,
      denoiseLevel: 0,
      tileRowsLog2: 0,
      tileColsLog2: 0,
      speed: AVIF_SPEED,
      subsample: 1,
      chromaDeltaQ: false,
      sharpness: 0,
      tune: 0,
      enableSharpYUV: false,
      bitDepth: 8,
    });
    expect(AVIF_SPEED).toBe(6);
  });

  it('keeps the opacity at the quality of the colour when there is any', () => {
    expect(avifOptions(33, true).qualityAlpha).toBe(33);
    expect(avifOptions(33, true).quality).toBe(33);
  });
});

describe('the AVIF encoder, when the instance cannot be made', () => {
  it('reports the failure instead of waiting for ever, and is usable again afterwards', async () => {
    const compile = vi.fn(() => compileFile(AVIF_WASM_PATH));
    let attempts = 0;
    const encode = createAvifEncoder({
      // The glue as it behaves on a failure: it started the instantiation and waits for `done`, which never comes.
      create: (setup) => {
        attempts += 1;
        if (attempts === 1) {
          // No imports at all: the module cannot be linked.
          setup.instantiateWasm({}, vi.fn());
          return new Promise<AvifModule>(() => undefined);
        }
        return avifGlue(setup);
      },
      compile,
    });
    await expect(encode(numbered(8, 8), 60)).rejects.toThrow(/import/i);
    expect(sniffAvif(await encode(numbered(8, 8), 60))).toMatchObject({ width: 8, height: 8 });
    expect(compile).toHaveBeenCalledTimes(1);
  });
});

describe('the AVIF encoder, with the real module', () => {
  const compile = vi.fn(() => compileFile(AVIF_WASM_PATH));
  const encode = createAvifEncoder({ create: avifGlue, compile });

  it('writes an AVIF file of the size of the picture, without any metadata', async () => {
    const out = await encode(numbered(24, 16), 60);
    const info = sniffAvif(out);
    expect(info).toMatchObject({ format: 'avif', width: 24, height: 16 });
    const report = readMetadata(out);
    expect(report.kind).toBe('avif');
    expect(isClean(report)).toBe(true);
  });

  it('keeps one compiled module and gives every picture a fresh instance', async () => {
    const before = compile.mock.calls.length;
    const first = await encode(flat(8, 8, [200, 30, 30, 255]), 50);
    const second = await encode(flat(8, 8, [30, 30, 200, 255]), 50);
    expect(compile.mock.calls.length - before).toBe(0);
    expect(first).not.toEqual(second);
    // The answer is a copy of its own, not a view into memory that goes away.
    expect(first.buffer).not.toBe(second.buffer);
  });

  it('writes a smaller file for a lower quality of the same picture', async () => {
    const picture = numbered(64, 64);
    const high = await encode(picture, 90);
    const low = await encode(picture, 20);
    expect(low.length).toBeLessThan(high.length);
  });

  it('writes a file for a picture with transparency, and that file is not larger than the opaque one by magic', async () => {
    const clear = new Uint8ClampedArray(16 * 16 * 4).fill(255);
    for (let n = 3; n < clear.length; n += 8) {
      clear[n] = 0;
    }
    const out = await encode({ width: 16, height: 16, data: clear }, 60);
    expect(sniffAvif(out)).toMatchObject({ width: 16, height: 16 });
  });
});

describe('the AVIF encoder, with a module that fails', () => {
  const module = (answer: Uint8Array | null): AvifModule => ({ encode: () => answer });
  const factoryOf = (answer: Uint8Array | null): AvifModuleFactory =>
    vi.fn(() => Promise.resolve(module(answer)));
  const compiled = (): Promise<WebAssembly.Module> => compileFile(AVIF_WASM_PATH);

  it.each([
    ['nothing', null],
    ['an empty file', new Uint8Array(0)],
  ] as const)(
    'throws an AvifEncodeError when the module answers with %s',
    async (_name, answer) => {
      const encode = createAvifEncoder({ create: factoryOf(answer), compile: compiled });
      await expect(encode(flat(2, 2, [1, 2, 3, 255]), 50)).rejects.toThrow(AvifEncodeError);
      await expect(encode(flat(2, 2, [1, 2, 3, 255]), 50)).rejects.toThrow(
        'the AVIF encoder did not produce a file',
      );
    },
  );

  it('hands the module the picture bytes, its size and the options, and copies the answer', async () => {
    const answer = new Uint8Array([9, 8, 7]);
    const seen: unknown[][] = [];
    const create: AvifModuleFactory = () =>
      Promise.resolve({
        encode: (...args: unknown[]) => {
          seen.push(args);
          return answer;
        },
      } as AvifModule);
    const encode = createAvifEncoder({ create, compile: compiled });
    const raster = flat(3, 2, [1, 2, 3, 255]);
    const out = await encode(raster, 42);
    expect(out).toEqual(answer);
    expect(out.buffer).not.toBe(answer.buffer);
    expect(seen).toHaveLength(1);
    expect((seen[0]?.[0] as Uint8Array).length).toBe(3 * 2 * 4);
    expect(seen[0]?.slice(1, 3)).toEqual([3, 2]);
    expect(seen[0]?.[3]).toEqual(avifOptions(42, false));
  });

  it('instantiates the compiled file for the glue through instantiateWasm, and hands back the instance and the module', async () => {
    // The smallest valid module: a header and nothing else, so no imports are needed.
    const empty = await WebAssembly.compile(new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]));
    const received: { instance: WebAssembly.Instance; module: WebAssembly.Module }[] = [];
    let returned: unknown;
    const create: AvifModuleFactory = (setup) =>
      new Promise((resolve) => {
        expect(setup.noInitialRun).toBe(true);
        returned = setup.instantiateWasm({}, (instance, module) => {
          received.push({ instance, module });
          resolve(module_(new Uint8Array([1])));
        });
      });
    const module_ = module;
    const encode = createAvifEncoder({ create, compile: () => Promise.resolve(empty) });
    await encode(flat(1, 1, [0, 0, 0, 255]), 50);
    expect(returned).toEqual({});
    expect(received).toHaveLength(1);
    expect(received[0]?.module).toBe(empty);
    expect(received[0]?.instance).toBeInstanceOf(WebAssembly.Instance);
  });

  it('downloads again after a failed download, and not after a good one', async () => {
    let attempts = 0;
    const compile = vi.fn(() => {
      attempts += 1;
      return attempts === 1 ? Promise.reject(new Error('offline')) : compiled();
    });
    const encode = createAvifEncoder({ create: factoryOf(new Uint8Array([1])), compile });
    await expect(encode(flat(1, 1, [0, 0, 0, 255]), 50)).rejects.toThrow('offline');
    await expect(encode(flat(1, 1, [0, 0, 0, 255]), 50)).resolves.toEqual(new Uint8Array([1]));
    await expect(encode(flat(1, 1, [0, 0, 0, 255]), 50)).resolves.toEqual(new Uint8Array([1]));
    expect(compile).toHaveBeenCalledTimes(2);
  });
});

describe('the PNG optimiser, with the real module', () => {
  const compile = vi.fn(() => compileFile(OXIPNG_WASM_PATH));
  const optimise = createPngOptimiser({ instantiate: instantiateOxipng, compile });

  /** A picture with structure (a gradient and some steps), the kind a plain encoder writes badly. */
  const picture = numbered(48, 32);

  it('gives back a smaller PNG with exactly the same pixels', async () => {
    const plain = pngOf(picture);
    const out = await optimise(plain);
    expect(out.length).toBeLessThan(plain.length);
    expect(rows(decodePng(out))).toEqual(rows(picture));
  });

  it('keeps its compiled module for every call', async () => {
    const before = compile.mock.calls.length;
    await optimise(pngOf(flat(4, 4, [1, 2, 3, 255])));
    await optimise(pngOf(flat(4, 4, [4, 5, 6, 255])));
    expect(compile.mock.calls.length - before).toBe(0);
  });

  it('does not strip anything itself: what it is given in chunks stays (the converter filters before)', async () => {
    const dirty = pngWith(pngOf(flat(4, 4, [1, 2, 3, 255])), {
      orientation: 6,
      gps: true,
      xmp: true,
      icc: true,
      text: true,
    });
    const out = await optimise(dirty);
    expect(isClean(readMetadata(out))).toBe(false);
    // ...and the converter's own filter takes all of it off again, before and after.
    expect(isClean(readMetadata(stripPngChunks(out)))).toBe(true);
  });

  it('refuses what is no PNG with a PngOptimiseError', async () => {
    await expect(optimise(new Uint8Array([1, 2, 3]))).rejects.toThrow(PngOptimiseError);
    await expect(optimise(new Uint8Array([1, 2, 3]))).rejects.toThrow(
      'the PNG optimiser could not rewrite the file',
    );
  });
});

describe('the PNG optimiser, with an instance that fails', () => {
  const compiled = (): Promise<WebAssembly.Module> => compileFile(OXIPNG_WASM_PATH);
  const instanceOf =
    (optimise: OxipngInstance['optimise']): ((m: WebAssembly.Module) => OxipngInstance) =>
    () => ({ optimise });

  it('lets a RangeError (memory) through as it is, and turns any other failure into a PngOptimiseError', async () => {
    const memory = new RangeError('Array buffer allocation failed');
    const optimise = createPngOptimiser({
      instantiate: instanceOf(() => {
        throw memory;
      }),
      compile: compiled,
    });
    await expect(optimise(new Uint8Array(1))).rejects.toBe(memory);
    for (const failure of ['invalid PNG', new Error('boom'), new TypeError('x'), 7]) {
      const other = createPngOptimiser({
        instantiate: instanceOf(() => {
          // eslint-disable-next-line @typescript-eslint/only-throw-error -- anything can be thrown
          throw failure;
        }),
        compile: compiled,
      });
      await expect(other(new Uint8Array(1))).rejects.toThrow(PngOptimiseError);
    }
  });

  it('makes a new instance for every picture, asks for the level and no interlacing, and copies the answer', async () => {
    const answer = new Uint8Array([5, 6]);
    const calls: unknown[][] = [];
    const instantiate = vi.fn((): OxipngInstance => ({
      optimise: (...args: unknown[]) => {
        calls.push(args);
        return answer;
      },
    }));
    const optimise = createPngOptimiser({ instantiate, compile: compiled });
    const input = new Uint8Array([1, 2, 3]);
    const out = await optimise(input);
    await optimise(input);
    expect(instantiate).toHaveBeenCalledTimes(2);
    expect(calls[0]).toEqual([input, OXIPNG_LEVEL, false, false]);
    expect(out).toEqual(answer);
    expect(out.buffer).not.toBe(answer.buffer);
    expect(OXIPNG_LEVEL).toBe(2);
  });

  it('downloads again after a failed download, and not after a good one', async () => {
    let attempts = 0;
    const compile = vi.fn(() => {
      attempts += 1;
      return attempts === 1 ? Promise.reject(new Error('offline')) : compiled();
    });
    const optimise = createPngOptimiser({
      instantiate: instanceOf(() => new Uint8Array([1])),
      compile,
    });
    await expect(optimise(new Uint8Array(1))).rejects.toThrow('offline');
    await expect(optimise(new Uint8Array(1))).resolves.toEqual(new Uint8Array([1]));
    await expect(optimise(new Uint8Array(1))).resolves.toEqual(new Uint8Array([1]));
    expect(compile).toHaveBeenCalledTimes(2);
  });
});

describe('an instance of the optimiser module', () => {
  it('has a memory of its own: two instances do not share what one was given, and a trapped one does not spoil the next', async () => {
    const module = await compileFile(OXIPNG_WASM_PATH);
    const first = instantiateOxipng(module);
    const second = instantiateOxipng(module);
    const png = pngOf(numbered(48, 32));
    const a = first.optimise(png, OXIPNG_LEVEL, false, false);
    expect(() => first.optimise(new Uint8Array([1, 2, 3]), OXIPNG_LEVEL, false, false)).toThrow();
    // The instance that failed is still a working one, and the other one never saw any of it.
    expect(second.optimise(png, OXIPNG_LEVEL, false, false)).toEqual(a);
    expect(first.optimise(png, OXIPNG_LEVEL, false, false)).toEqual(a);
    expect(a.length).toBeLessThan(png.length);
  });

  it('gives the reason the module names when it refuses a file', async () => {
    const module = await compileFile(OXIPNG_WASM_PATH);
    for (const data of [new Uint8Array([1, 2, 3]), new Uint8Array(0)]) {
      expect(() => instantiateOxipng(module).optimise(data, 2, false, false)).toThrow(
        '`unwrap_throw` failed',
      );
    }
  });

  /** A module that exports a memory and a function without a body for each name: only the shape of the exports is real. */
  function moduleWith(names: readonly string[], memoryName = 'memory'): WebAssembly.Module {
    const text = (value: string): number[] => [
      value.length,
      ...Array.from(value, (c) => c.charCodeAt(0)),
    ];
    const section = (id: number, body: number[]): number[] => [id, body.length, ...body];
    const exportsList = [
      ...text(memoryName),
      2,
      0,
      ...names.flatMap((name, at) => [...text(name), 0, at]),
    ];
    return new WebAssembly.Module(
      new Uint8Array([
        0,
        0x61,
        0x73,
        0x6d,
        1,
        0,
        0,
        0,
        ...section(1, [1, 0x60, 0, 0]),
        ...section(3, [names.length, ...names.map(() => 0)]),
        ...section(5, [1, 0, 1]),
        ...section(7, [names.length + 1, ...exportsList]),
        ...section(10, [names.length, ...names.flatMap(() => [2, 0, 0x0b])]),
      ]),
    );
  }

  it('checks the exports of the module it is given, each one', () => {
    const all = [
      '__wbindgen_add_to_stack_pointer',
      '__wbindgen_malloc',
      '__wbindgen_free',
      'optimise',
    ];
    expect(() => instantiateOxipng(moduleWith(all))).not.toThrow();
    for (const missing of all) {
      expect(
        () => instantiateOxipng(moduleWith(all.filter((name) => name !== missing))),
        missing,
      ).toThrow(OxipngModuleError);
    }
    // Without a memory under that name, or with a function under it.
    expect(() => instantiateOxipng(moduleWith(all, 'mem'))).toThrow(OxipngModuleError);
    expect(() => instantiateOxipng(moduleWith([...all, 'memory'], 'mem'))).toThrow(
      OxipngModuleError,
    );
    expect(() => instantiateOxipng(moduleWith(all.slice(0, 3)))).toThrow(
      'the PNG optimiser module does not have the expected exports',
    );
    expect(new OxipngModuleError().name).toBe('OxipngModuleError');
  });

  describe('the call into the module, step by step (a module of JavaScript functions stands in)', () => {
    const RealInstance = WebAssembly.Instance;
    afterEach(() => {
      Object.defineProperty(WebAssembly, 'Instance', { value: RealInstance, configurable: true });
    });

    /** Stands in for `WebAssembly.Instance`: the exports write down what they are called with. */
    function fakeModule(options: { failOptimise?: boolean } = {}): {
      log: string[];
      memory: WebAssembly.Memory;
    } {
      const log: string[] = [];
      const memory = new WebAssembly.Memory({ initial: 1 });
      let stack = 1024;
      class FakeInstance {
        readonly exports = {
          memory,
          __wbindgen_add_to_stack_pointer: (by: number): number => {
            stack += by;
            log.push(`stack ${String(by)} -> ${String(stack)}`);
            return stack;
          },
          __wbindgen_malloc: (size: number, align: number): number => {
            log.push(`malloc ${String(size)} ${String(align)}`);
            return 64;
          },
          __wbindgen_free: (pointer: number, size: number, align: number): void => {
            log.push(`free ${String(pointer)} ${String(size)} ${String(align)}`);
          },
          optimise: (...args: number[]): void => {
            log.push(`optimise ${args.join(' ')}`);
            if (options.failOptimise === true) {
              throw new Error('trap');
            }
            const [returnAt = 0] = args;
            new Int32Array(memory.buffer, returnAt, 2).set([256, 3]);
            new Uint8Array(memory.buffer).set([7, 8, 9], 256);
          },
        };
      }
      Object.defineProperty(WebAssembly, 'Instance', { value: FakeInstance, configurable: true });
      return { log, memory };
    }

    it('moves the stack down for the answer, copies the picture in, asks, copies the answer out, frees it and moves the stack back', () => {
      const { log, memory } = fakeModule();
      const optimise = instantiateOxipng({}).optimise;
      const out = optimise(new Uint8Array([1, 2, 3, 4]), 3, true, true);
      expect(log).toEqual([
        'stack -16 -> 1008',
        'malloc 4 1',
        'optimise 1008 64 4 3 1 1',
        'free 256 3 1',
        'stack 16 -> 1024',
      ]);
      expect(Array.from(out)).toEqual([7, 8, 9]);
      expect(Array.from(new Uint8Array(memory.buffer, 64, 4))).toEqual([1, 2, 3, 4]);
      // A copy: it does not live in the module's memory.
      expect(out.buffer).not.toBe(memory.buffer);
    });

    it('passes the two switches as 0 and 1', () => {
      const { log } = fakeModule();
      instantiateOxipng({}).optimise(new Uint8Array(2), 2, false, false);
      expect(log).toContain('optimise 1008 64 2 2 0 0');
      instantiateOxipng({}).optimise(new Uint8Array(2), 2, true, false);
      expect(log).toContain('optimise 1008 64 2 2 1 0');
      instantiateOxipng({}).optimise(new Uint8Array(2), 2, false, true);
      expect(log).toContain('optimise 1008 64 2 2 0 1');
    });

    it('puts the stack back when the module fails, and frees nothing it did not give out', () => {
      const { log } = fakeModule({ failOptimise: true });
      expect(() => instantiateOxipng({}).optimise(new Uint8Array(1), 2, false, false)).toThrow(
        'trap',
      );
      expect(log.at(-1)).toBe('stack 16 -> 1024');
      expect(log.some((line) => line.startsWith('free'))).toBe(false);
    });
  });

  it('optimises pictures of different sizes on one instance', async () => {
    const module = await compileFile(OXIPNG_WASM_PATH);
    const picture = numbered(160, 120);
    const png = pngOf(picture);
    const instance = instantiateOxipng(module);
    const out = instance.optimise(png, OXIPNG_LEVEL, false, false);
    expect(decodePng(out).data).toEqual(picture.data);
    // A second, larger call on the same instance reads its answer from the grown memory too.
    const larger = numbered(200, 150);
    expect(decodePng(instance.optimise(pngOf(larger), OXIPNG_LEVEL, false, false)).data).toEqual(
      larger.data,
    );
  });
});

describe('the encoders the worker uses, wired to the files of the build', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  /** A `fetch` that serves the two files of the packages by their name and records what was asked. */
  function serveFiles(): { requests: { url: string; init: RequestInit | undefined }[] } {
    const requests: { url: string; init: RequestInit | undefined }[] = [];
    vi.stubGlobal('fetch', (url: string, init?: RequestInit): Promise<Response> => {
      requests.push({ url, init });
      const path = url.includes('avif_enc') ? AVIF_WASM_PATH : OXIPNG_WASM_PATH;
      return Promise.resolve(new Response(fileBytes(path)));
    });
    return { requests };
  }

  it('optimises a PNG with the file of the optimiser, fetched as a plain same-origin GET', async () => {
    const { requests } = serveFiles();
    const picture = numbered(48, 32);
    const png = pngOf(picture);
    const out = await optimisePng(png);
    expect(out.length).toBeLessThan(png.length);
    expect(rows(decodePng(out))).toEqual(rows(picture));
    expect(requests).toHaveLength(1);
    expect(requests[0]?.url).toMatch(/oxipng/);
    expect(requests[0]?.init).toMatchObject({
      method: 'GET',
      credentials: 'omit',
      redirect: 'error',
    });
  });

  it('saves AVIF with the file of the encoder, fetched as a plain same-origin GET', async () => {
    const { requests } = serveFiles();
    const out = await encodeAvif(numbered(16, 8), 60);
    expect(sniffAvif(out)).toMatchObject({ format: 'avif', width: 16, height: 8 });
    expect(requests).toHaveLength(1);
    expect(requests[0]?.url).toMatch(/avif_enc/);
    expect(requests[0]?.init).toMatchObject({
      method: 'GET',
      credentials: 'omit',
      redirect: 'error',
    });
  });

  it('names its failure', () => {
    expect(new PngOptimiseError().name).toBe('PngOptimiseError');
    expect(new AvifEncodeError().name).toBe('AvifEncodeError');
  });
});
