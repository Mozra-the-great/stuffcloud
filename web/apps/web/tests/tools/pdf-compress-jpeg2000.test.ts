import { createHash } from 'node:crypto';
import { readFileSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { readJpeg2000Header } from '../../src/tools/pdf-compress/jpeg2000.ts';
import {
  decodeWithOpenJpeg,
  growMemory,
  Jpeg2000Error,
  MAX_MEMORY_BYTES,
  OpenJpegModuleError,
} from '../../src/tools/pdf-compress/openjpeg-instance.ts';
import {
  createJpeg2000Decoder,
  decodeJpeg2000,
  OPENJPEG_WASM_BYTES,
} from '../../src/tools/pdf-compress/openjpeg.ts';
import { readRepoFile } from '../helpers.ts';
import { OPENJPEG_WASM_PATH } from '../pdf-compress-codec.ts';
import { encodeJpeg2000 } from '../picture-encoders.ts';
import { random, whole } from '../raster-helpers.ts';
import { compileFile } from '../wasm-helpers.ts';

const text = (value: string): number[] => Array.from(value, (letter) => letter.charCodeAt(0));
const u32 = (value: number): number[] => [24, 16, 8, 0].map((shift) => (value >>> shift) & 255);

function samples(length: number, seed = 1): Uint8Array {
  const next = random(seed);
  return Uint8Array.from({ length }, () => whole(next, 0, 255));
}

const stream = encodeJpeg2000(samples(40 * 30 * 3), 40, 30, { components: 3 });

/** A box of a JP2 file; `length` overrides what it says about its size. */
function box(type: string, body: ArrayLike<number>, length = body.length + 8): number[] {
  return [...u32(length), ...text(type), ...Array.from(body)];
}

const SIGNATURE = box('jP  ', [0x0d, 0x0a, 0x87, 0x0a]);
const colr = (method: number, ...rest: number[]): number[] => box('colr', [method, 0, 0, ...rest]);

function jp2(header: readonly number[], ...after: number[][]): Uint8Array {
  return Uint8Array.from([
    ...SIGNATURE,
    ...box('jp2h', header),
    ...(after.length === 0 ? box('jp2c', stream) : after.flat()),
  ]);
}

/** The stream with some of its bytes replaced. */
function changed(changes: Readonly<Record<number, number>>, source = stream): Uint8Array {
  const bytes = source.slice();
  for (const [at, value] of Object.entries(changes)) {
    bytes[Number(at)] = value;
  }
  return bytes;
}

describe('readJpeg2000Header', () => {
  const plain = { width: 40, height: 30, components: 3 };

  it('reads the size and the components of a bare stream, which says nothing about its colours', () => {
    expect(readJpeg2000Header(stream)).toEqual({ ...plain, colour: 'none' });
    // Where the bytes lie in a larger buffer does not matter.
    const room = new Uint8Array(stream.length + 5);
    room.set(stream, 5);
    expect(readJpeg2000Header(room.subarray(5))).toEqual({ ...plain, colour: 'none' });
  });

  it('takes a bare stream for one although a byte of it is where a file has the same', () => {
    // The byte at 11, the last of the width, is a line feed as in the signature of a file.
    expect(readJpeg2000Header(changed({ 10: 1, 11: 10 }))).toMatchObject({ width: 266 });
  });

  it('takes the place of the picture on its grid off its size', () => {
    // The offsets are the 32-bit numbers at 16 and 20.
    expect(readJpeg2000Header(changed({ 19: 7, 23: 9 }))).toMatchObject({ width: 33, height: 21 });
  });

  it('reads the colours a file names: a number, a profile, or none', () => {
    expect(readJpeg2000Header(jp2(colr(1, ...u32(16))))).toEqual({ ...plain, colour: 16 });
    expect(readJpeg2000Header(jp2(colr(1, ...u32(17))))?.colour).toBe(17);
    expect(readJpeg2000Header(jp2(colr(2, 1, 2, 3, 4)))?.colour).toBe('profile');
    expect(readJpeg2000Header(jp2(box('ihdr', [1])))?.colour).toBe('none');
    // The first of several colour boxes counts.
    expect(readJpeg2000Header(jp2([...colr(1, ...u32(18)), ...colr(1, ...u32(16))]))?.colour).toBe(
      18,
    );
  });

  it('gives nothing for a colour box of another method, or one that is cut short', () => {
    expect(readJpeg2000Header(jp2(colr(3, ...u32(16))))).toBeUndefined();
    expect(readJpeg2000Header(jp2(colr(1, 0, 0, 0)))).toBeUndefined();
    expect(readJpeg2000Header(jp2(colr(2, 0, 0, 0)))).toBeUndefined();
  });

  it('gives nothing for a file with a palette or a list of channels', () => {
    for (const type of ['pclr', 'cmap', 'cdef']) {
      expect(readJpeg2000Header(jp2([...colr(1, ...u32(16)), ...box(type, [0])])), type).toBe(
        undefined,
      );
    }
  });

  it('gives nothing for a file without a header box or without a stream', () => {
    expect(readJpeg2000Header(Uint8Array.from([...SIGNATURE, ...box('jp2c', stream)]))).toBe(
      undefined,
    );
    expect(readJpeg2000Header(jp2(colr(1, ...u32(16)), box('free', [1])))).toBeUndefined();
    expect(readJpeg2000Header(jp2(colr(1, ...u32(16)), box('jp2c', [1, 2, 3])))).toBeUndefined();
  });

  it('takes a last box of open length, and gives nothing for a box that is too short or too long', () => {
    const header = colr(1, ...u32(16));
    expect(readJpeg2000Header(jp2(header, box('jp2c', stream, 0)))?.colour).toBe(16);
    expect(readJpeg2000Header(jp2(header, box('jp2c', stream, stream.length + 9)))).toBeUndefined();
    expect(readJpeg2000Header(jp2(header, box('jp2c', stream), box('free', [], 7)))).toBe(
      undefined,
    );
    expect(readJpeg2000Header(jp2(header, box('jp2c', stream), box('free', [])))).toBeDefined();
    // Fewer bytes than a box has at least are the end.
    const rest = [1, 2, 3, 4, 5, 6, 7];
    expect(readJpeg2000Header(jp2(header, box('jp2c', stream), rest))?.colour).toBe(16);
    // A broken box inside the header box.
    expect(readJpeg2000Header(jp2([...header, ...box('res ', [], 99)]))).toBeUndefined();
  });

  it('gives nothing for a stream without its markers, or cut anywhere in its size segment', () => {
    for (const at of [0, 1, 2, 3]) {
      expect(readJpeg2000Header(changed({ [at]: 0 })), String(at)).toBeUndefined();
    }
    // 42 bytes and three for each of the three components.
    expect(readJpeg2000Header(stream.subarray(0, 51))).toBeDefined();
    for (const length of [0, 1, 11, 41, 42, 50]) {
      expect(readJpeg2000Header(stream.subarray(0, length)), String(length)).toBeUndefined();
    }
    // No component at all is a size without samples; whoever asks for one or three does not find them.
    expect(readJpeg2000Header(changed({ 41: 0 }).subarray(0, 42))).toMatchObject({ components: 0 });
    expect(readJpeg2000Header(changed({ 41: 0 }).subarray(0, 41))).toBeUndefined();
  });

  it('gives nothing for samples of another depth or spacing, in any component', () => {
    for (const component of [0, 1, 2]) {
      const entry = 42 + component * 3;
      for (const change of [
        { [entry]: 11 },
        { [entry]: 135 },
        { [entry + 1]: 2 },
        { [entry + 2]: 2 },
      ]) {
        expect(readJpeg2000Header(changed(change)), JSON.stringify(change)).toBeUndefined();
      }
    }
  });

  it('never throws, whatever the bytes are', () => {
    const next = random(9);
    const file = jp2(colr(1, ...u32(16)));
    for (let turn = 0; turn < 3000; turn += 1) {
      const source = turn % 2 === 0 ? file : stream;
      const bytes = changed(
        { [whole(next, 0, 90)]: whole(next, 0, 255), [whole(next, 0, 90)]: whole(next, 0, 255) },
        source.slice(0, whole(next, 0, 140)),
      );
      const header = readJpeg2000Header(bytes);
      if (header !== undefined) {
        expect(Number.isInteger(header.width) && Number.isInteger(header.height)).toBe(true);
      }
    }
  });
});

const compiled = compileFile(OPENJPEG_WASM_PATH);

describe('the OpenJPEG file', () => {
  it('is the one of the installed package, with its size and its row in the register', () => {
    expect(OPENJPEG_WASM_BYTES).toBe(statSync(OPENJPEG_WASM_PATH).size);
    const row = readRepoFile('docs/THIRD-PARTY-ASSETS.md')
      .split('\n')
      .find((line) => line.includes('`openjpeg.wasm`'));
    expect(row).toContain(
      createHash('sha256').update(readFileSync(OPENJPEG_WASM_PATH)).digest('hex'),
    );
    expect(row).toContain('220 817');
    const { version } = JSON.parse(
      readFileSync(join(dirname(OPENJPEG_WASM_PATH), '..', 'package.json'), 'utf8'),
    ) as { version: string };
    expect(row).toContain(`pdfjs-dist@${version}`);
  });
});

describe('decodeWithOpenJpeg', () => {
  it('gives every sample of a picture without loss, grey and colour, also of one larger than the first memory', async () => {
    for (const [width, height, components] of [
      [40, 30, 1],
      [40, 30, 3],
      [700, 400, 3],
    ] as const) {
      const wanted =
        width === 700
          ? new Uint8Array(width * height * components).map((_, at) => (at >> 6) & 255)
          : samples(width * height * components, 2);
      const file = encodeJpeg2000(wanted, width, height, { components });
      const found = decodeWithOpenJpeg(await compiled, file, components);
      expect(found).toBeInstanceOf(Uint8ClampedArray);
      expect(Buffer.from(found).equals(wanted)).toBe(true);
    }
  });

  it('says a damaged picture cannot be read, and reads the next one', async () => {
    const module = await compiled;
    const broken = stream.slice();
    broken.fill(255, 60);
    expect(() => decodeWithOpenJpeg(module, broken, 3)).toThrow(Jpeg2000Error);
    expect(() => decodeWithOpenJpeg(module, new Uint8Array(100), 3)).toThrow(
      'the JPEG 2000 picture could not be read',
    );
    expect(decodeWithOpenJpeg(module, stream, 3)).toHaveLength(40 * 30 * 3);
  });

  it('stops a picture that needs more memory than the limit', async () => {
    const module = await compiled;
    const large = encodeJpeg2000(new Uint8Array(3000 * 2000), 3000, 2000, { components: 1 });
    expect(() => decodeWithOpenJpeg(module, large, 1, 20 * 1024 * 1024)).toThrow();
    expect(decodeWithOpenJpeg(module, large, 1)).toHaveLength(6_000_000);
    // There is not even room for the file itself.
    expect(() => decodeWithOpenJpeg(module, new Uint8Array(30_000_000), 1, 20_000_000)).toThrow(
      Jpeg2000Error,
    );
    expect(MAX_MEMORY_BYTES).toBe(1_073_741_824);
  }, 60_000);
});

describe('the errors', () => {
  it('carry their names', () => {
    expect(new Jpeg2000Error().name).toBe('Jpeg2000Error');
    expect(new OpenJpegModuleError().name).toBe('OpenJpegModuleError');
  });
});

describe('growMemory', () => {
  const PAGE = 65_536;

  it('grows to what is asked for, or by a fifth when that is more, in whole pages', () => {
    const memory = new WebAssembly.Memory({ initial: 10 });
    expect(growMemory(memory, 20 * PAGE - 1, 100 * PAGE)).toBe(1);
    expect(memory.buffer.byteLength).toBe(20 * PAGE);
    expect(growMemory(memory, 20 * PAGE + 1, 100 * PAGE)).toBe(1);
    expect(memory.buffer.byteLength).toBe(24 * PAGE);
  });

  it('grows up to the limit and not beyond', () => {
    const memory = new WebAssembly.Memory({ initial: 10 });
    expect(growMemory(memory, 11 * PAGE + 1, 11 * PAGE)).toBe(0);
    expect(memory.buffer.byteLength).toBe(10 * PAGE);
    expect(growMemory(memory, 11 * PAGE, 11 * PAGE)).toBe(1);
    expect(memory.buffer.byteLength).toBe(11 * PAGE);
  });

  it('says so when the browser gives no more', () => {
    const memory = new WebAssembly.Memory({ initial: 1, maximum: 2 });
    expect(growMemory(memory, 3 * PAGE, 9 * PAGE)).toBe(0);
  });
});

describe('the imports and exports of the module', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  type Imports = Record<string, Record<string, (...values: number[]) => number | undefined>>;

  /** Runs `play` in the place of the module's `decode`, with the functions the module was given. */
  function fake(
    play: (
      imports: Record<string, (...values: number[]) => number | undefined>,
      memory: WebAssembly.Memory,
    ) => number,
    exports: Readonly<Record<string, unknown>> = {},
  ): { start: ReturnType<typeof vi.fn>; decode: ReturnType<typeof vi.fn> } {
    const memory = new WebAssembly.Memory({ initial: 1 });
    const start = vi.fn();
    const decode = vi.fn();
    class Instance {
      readonly exports: Record<string, unknown>;
      constructor(_module: unknown, imports: Imports) {
        const given = imports['a'] ?? {};
        decode.mockImplementation(() => play(given, memory));
        this.exports = { i: memory, j: start, k: () => 64, m: decode, ...exports };
      }
    }
    vi.stubGlobal('WebAssembly', { Memory: WebAssembly.Memory, Instance });
    return { start, decode };
  }

  const module = {} as WebAssembly.Module;

  it('refuses a module without one of the exports', () => {
    for (const name of ['i', 'j', 'k', 'm']) {
      fake(() => 0, { [name]: 7 });
      expect(() => decodeWithOpenJpeg(module, new Uint8Array(1), 1), name).toThrow(
        OpenJpegModuleError,
      );
      vi.unstubAllGlobals();
    }
    fake(() => 0, { m: undefined });
    expect(() => decodeWithOpenJpeg(module, new Uint8Array(1), 1)).toThrow(
      'the JPEG 2000 module does not have the expected exports',
    );
  });

  it('starts the module, puts the file into its memory and asks for the components wanted', () => {
    const seen: number[] = [];
    const { start, decode } = fake((imports, memory) => {
      expect(start).toHaveBeenCalledTimes(1);
      seen.push(...new Uint8Array(memory.buffer, 64, 3));
      imports['f']?.(64, 2);
      return 0;
    });
    const found = decodeWithOpenJpeg(module, Uint8Array.of(5, 6, 7), 3);
    expect(seen).toEqual([5, 6, 7]);
    expect(decode).toHaveBeenCalledWith(64, 3, 3, 0, 0, 0, 1);
    // A copy, not a view into the memory of the module.
    expect(Array.from(found)).toEqual([5, 6]);
    expect(found.buffer.byteLength).toBe(2);
  });

  it('puts a picture together that comes one component after the other', () => {
    fake((imports, memory) => {
      new Int32Array(memory.buffer, 128, 2).set([10, 300]);
      // A component before there is room for it has no place to go.
      imports['g']?.(128, 0, 2, 2);
      imports['h']?.(4);
      imports['g']?.(128, 0, 2, 2);
      new Int32Array(memory.buffer, 128, 2).set([-4, 21]);
      imports['g']?.(128, 1, 2, 2);
      return 0;
    });
    expect(Array.from(decodeWithOpenJpeg(module, Uint8Array.of(1), 2))).toEqual([10, 0, 255, 21]);
  });

  it('answers what the module asks of a system with errors, and its texts with nothing', () => {
    const answers: (number | undefined)[] = [];
    fake((imports) => {
      for (const name of ['a', 'e', 'b', 'd']) {
        answers.push(imports[name]?.(1, 2, 3, 4));
      }
      answers.push(imports['c']?.(2 ** 31 - 2 ** 32), imports['c']?.(70_000));
      imports['h']?.(1);
      return 0;
    });
    decodeWithOpenJpeg(module, Uint8Array.of(1), 1);
    // A size of 2 GiB arrives as a negative number: it is still too much.
    expect(answers).toEqual([undefined, undefined, 8, 70, 0, 1]);
  });

  it('says so when the module reports an error, gives no picture or has no room for the file', () => {
    fake((imports) => {
      imports['h']?.(1);
      return 1;
    });
    expect(() => decodeWithOpenJpeg(module, Uint8Array.of(1), 1)).toThrow(Jpeg2000Error);
    fake(() => 0);
    expect(() => decodeWithOpenJpeg(module, Uint8Array.of(1), 1)).toThrow(Jpeg2000Error);
    const { decode } = fake(() => 0, { k: () => 0 });
    expect(() => decodeWithOpenJpeg(module, Uint8Array.of(1), 1)).toThrow(Jpeg2000Error);
    expect(decode).not.toHaveBeenCalled();
  });
});

describe('the reader of the worker', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('downloads the file once, when the first picture comes up', async () => {
    const compile = vi.fn(() => compiled);
    const decode = createJpeg2000Decoder(compile);
    expect(compile).not.toHaveBeenCalled();
    expect(await decode(stream, 3)).toHaveLength(3600);
    expect(await decode(stream, 3)).toHaveLength(3600);
    expect(compile).toHaveBeenCalledTimes(1);
  });

  it('tries again after a download that failed', async () => {
    const compile = vi
      .fn(() => compiled)
      .mockImplementationOnce(() => Promise.reject(new Error('offline')));
    const decode = createJpeg2000Decoder(compile);
    await expect(decode(stream, 3)).rejects.toThrow('offline');
    expect(await decode(stream, 3)).toHaveLength(3600);
    expect(compile).toHaveBeenCalledTimes(2);
  });

  it('takes the file of the build from the own origin, and only at its full size', async () => {
    const bytes = readFileSync(OPENJPEG_WASM_PATH);
    let body = bytes.subarray(1);
    const fetcher = vi.fn((url: string) => {
      expect(new URL(url).origin).toBe('https://app.example');
      expect(url).toContain('openjpeg');
      return Promise.resolve(new Response(new Uint8Array(body)));
    });
    vi.stubGlobal('fetch', fetcher);
    vi.stubGlobal('location', { origin: 'https://app.example' });
    await expect(decodeJpeg2000(stream, 3)).rejects.toThrow('smaller than the build says');
    body = bytes;
    expect(await decodeJpeg2000(stream, 3)).toHaveLength(3600);
    expect(fetcher).toHaveBeenCalledTimes(2);
  });
});
