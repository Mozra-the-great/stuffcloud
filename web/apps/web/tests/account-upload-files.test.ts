import { Blob as NodeBlob, File as NodeFile } from 'node:buffer';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { inflateRawSync } from 'node:zlib';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { bundle, FOLD_BYTES, type SiteFile } from '../src/account/upload/bundle.ts';
import { FOR_PROGRAMS, isHidden, isLeftOut, mistakeIn } from '../src/account/upload/check.ts';
import {
  entriesOf,
  MOST_READ,
  readDrop,
  selectionOf,
  type Selection,
} from '../src/account/upload/picked.ts';
import { createBundleRunner } from '../src/account/upload/runner.ts';
import { crc32 } from '../src/pdf/crc32.ts';
import { buildZip, ZipLimitError } from '../src/pdf/zip.ts';

import { talkToWorker } from './worker-entry.ts';

vi.mock('../src/pdf/zip.ts', async (original) => {
  const actual = await original<{ readonly buildZip: typeof buildZip }>();
  return { ...actual, buildZip: vi.fn(actual.buildZip) };
});

// The files of an upload before anything is sent (#52): what was picked, what is wrong with it, and the archive.

beforeEach(() => {
  // Those of jsdom cannot be read as a stream.
  vi.stubGlobal('Blob', NodeBlob);
  vi.stubGlobal('File', NodeFile);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const file = (name: string, folder?: string, content = 'x'): File =>
  Object.assign(new File([content], name), {
    webkitRelativePath: folder === undefined ? '' : `${folder}/${name}`,
  });
const paths = (selection: Selection): readonly string[] =>
  selection.kind === 'files' ? selection.files.map((one) => one.path) : [];

interface Entry {
  readonly fullPath: string;
  readonly isFile: boolean;
}
const fileEntry = (fullPath: string, broken = false): FileSystemEntry =>
  ({
    fullPath,
    isFile: true,
    file: (resolve: (one: File) => void, reject: (error: Error) => void) => {
      if (broken) {
        reject(new Error('gone'));
      } else {
        resolve(file(String(fullPath.split('/').at(-1))));
      }
    },
  }) satisfies Entry & { file: unknown } as unknown as FileSystemEntry;
const folderEntry = (fullPath: string, ...parts: FileSystemEntry[][]): FileSystemEntry =>
  ({
    fullPath,
    isFile: false,
    createReader: () => {
      const rest = [...parts];
      return {
        readEntries: (resolve: (found: FileSystemEntry[]) => void) => {
          resolve(rest.shift() ?? []);
        },
      };
    },
  }) as unknown as FileSystemEntry;

describe('what was picked', () => {
  it('sends one archive as it is, and nothing else', () => {
    const archive = file('Site.ZIP');
    expect(selectionOf([archive])).toEqual({ kind: 'archive', archive });
    expect(paths(selectionOf([file('a.zip'), file('b.zip')]))).toEqual(['a.zip', 'b.zip']);
    expect(paths(selectionOf([file('a.zip.txt')]))).toEqual(['a.zip.txt']);
    expect(selectionOf([])).toEqual({ kind: 'files', files: [] });
  });

  it('takes the content of a folder, and only of the outer one', () => {
    const inside = [file('index.html', 'site'), file('a.css', 'site/css')];
    expect(paths(selectionOf(inside))).toEqual(['index.html', 'css/a.css']);
    const deep = [file('index.html', 'site/dist'), file('a.css', 'site/dist')];
    expect(paths(selectionOf(deep))).toEqual(['dist/index.html', 'dist/a.css']);
    const two = [file('index.html', 'one'), file('a.css', 'other')];
    expect(paths(selectionOf(two))).toEqual(['one/index.html', 'other/a.css']);
    expect(paths(selectionOf([file('index.html')]))).toEqual(['index.html']);
    const mixed = [file('a.html', 'one'), file('one')];
    expect(paths(selectionOf(mixed))).toEqual(['one/a.html', 'one']);
  });
});

describe('what was dropped', () => {
  it('asks for the entries, and leaves out what is no file', () => {
    const entry = fileEntry('/a');
    const items = [{ webkitGetAsEntry: () => entry }, { webkitGetAsEntry: () => null }];
    expect(entriesOf(items as unknown as DataTransferItem[])).toEqual([entry]);
  });

  it('walks through folders until the browser has no more of them', async () => {
    const css = folderEntry('/site/css', [fileEntry('/site/css/a.css')]);
    const site = folderEntry('/site', [fileEntry('/site/index.html')], [css]);
    const found = await readDrop([site]);
    expect(found.kind === 'files' && found.files.map(({ path }) => path)).toEqual([
      'index.html',
      'css/a.css',
    ]);
  });

  it('knows one archive from a folder with an archive in it', async () => {
    await expect(readDrop([fileEntry('/a.zip')])).resolves.toMatchObject({ kind: 'archive' });
    for (const dropped of [
      [folderEntry('/x', [fileEntry('/x/a.zip')])],
      [fileEntry('/a.zip'), folderEntry('/x')],
    ]) {
      const found = await readDrop(dropped);
      expect(found).toMatchObject({ kind: 'files', files: [{ path: 'a.zip' }] });
    }
    await expect(readDrop([folderEntry('/x')])).resolves.toEqual({ kind: 'files', files: [] });
  });

  it('names what cannot be read', async () => {
    const site = folderEntry('/site', [fileEntry('/site/a'), fileEntry('/site/b', true)]);
    await expect(readDrop([site])).resolves.toEqual({ kind: 'unreadable', path: 'site/b' });
  });

  it('stops where no archive has room for more', async () => {
    const four = ['/1', '/2', '/3', '/4'].map((path) => fileEntry(path));
    const found = await readDrop(four, 3);
    expect(found.kind === 'files' && found.files.map(({ path }) => path)).toEqual(['1', '2', '3']);
    // One more than `buildZip` takes.
    expect(MOST_READ).toBe(65_535);
  });
});

describe('what is wrong before anything is sent', () => {
  const most = { bytes: 10, files: 3, folders: 9 };
  const of = (...names: string[]): SiteFile[] =>
    names.map((path) => ({ path, file: new Blob(['xx']) }));

  it('knows the names that the server leaves out', () => {
    const left = ['__MACOSX/a', '.DS_Store', 'a/._b', 'a/THUMBS.DB', 'Desktop.ini', 'a/.nojekyll'];
    expect(left.filter((path) => !isLeftOut(path))).toEqual([]);
    const kept = [
      '__macosx/a',
      'a/.gitkeep/b',
      '.ds_store',
      '.nojekyll/a',
      '.GITKEEP',
      'thumbs.dbx',
      'xdesktop.ini',
    ];
    expect(kept.filter(isLeftOut)).toEqual([]);
    const root = resolve(import.meta.dirname, '../../../..');
    const source = readFileSync(resolve(root, 'crates/core/src/unzip.rs'), 'utf8');
    const [, programs] = /const FOR_PROGRAMS: \[&str; \d+\] = \[(.*?)\];/s.exec(source) ?? [];
    expect(JSON.parse(`[${String(programs)}]`)).toEqual(FOR_PROGRAMS);
    const [, rubbish] = /fn is_rubbish\(.*?\{\n(.*?)\n\}/s.exec(source) ?? [];
    expect([...String(rubbish).matchAll(/"(.*?)"/g)].map(([, name]) => name)).toEqual([
      '__MACOSX',
      '.DS_Store',
      '._',
      'Thumbs.db',
      'desktop.ini',
    ]);
  });

  it('finds the hidden names', () => {
    const hidden = ['.env', 'a/.git/b', '.git/.gitignore', '.nojekyll/a'];
    expect(hidden.filter((path) => !isHidden(path))).toEqual([]);
    expect(['a.b', '.gitignore', 'x/.DS_Store', '._a/b', 'a/b'].filter(isHidden)).toEqual([]);
  });

  it.each([
    ['nothing', [], { kind: 'empty' }],
    ['only what is left out', ['.DS_Store'], { kind: 'empty' }],
    ['hidden names', ['index.html', '.env', 'a/.b'], { kind: 'hidden', paths: ['.env', 'a/.b'] }],
    ['no page', ['a.html', 'a/b/index.html'], { kind: 'no-index' }],
    ['a page beside the folder', ['a.html', 'a/index.html'], { kind: 'no-index' }],
    ['a folder with a longer name', ['a/index.html', 'ab/x'], { kind: 'no-index' }],
    ['a page of another name', ['xindex.html', 'a/index.htmlx'], { kind: 'no-index' }],
    ['a page one folder too deep', ['a/b/index.html', 'a/c'], { kind: 'no-index' }],
    ['a folder with a page of another name', ['a/index.htmlx'], { kind: 'no-index' }],
    ['too many', ['index.html', 'a', 'b', 'c'], { kind: 'too-many', files: 4 }],
    ['a page', ['index.html', 'a', 'b', '.DS_Store'], undefined],
    ['a page in the one folder with a longer name', ['site/index.html', 'site/a'], undefined],
    ['a page in the one folder', ['a/index.html', 'a/b/c', '__MACOSX/a'], undefined],
  ])('%s', (_name, names, mistake) => {
    expect(mistakeIn(of(...names), most)).toEqual(mistake);
  });

  it('counts the bytes, without those of what is left out', () => {
    const large = { path: 'index.html', file: new Blob(['x'.repeat(10)]) };
    expect(mistakeIn([large, ...of('.DS_Store')], most)).toBeUndefined();
    expect(mistakeIn([large, ...of('a')], most)).toEqual({ kind: 'too-large', bytes: 12 });
  });
});

/** Reads the archive with the directory at its end. */
async function unpack(archive: Blob): Promise<Map<string, Buffer>> {
  const bytes = Buffer.from(await archive.arrayBuffer());
  const found = new Map<string, Buffer>();
  let at = bytes.readUInt32LE(bytes.length - 6);
  for (let left = bytes.readUInt16LE(bytes.length - 12); left > 0; left -= 1) {
    const [sum, packed, size] = [16, 20, 24].map((field) => bytes.readUInt32LE(at + field));
    const length = bytes.readUInt16LE(at + 28);
    const start = bytes.readUInt32LE(at + 42) + 30 + length;
    const content = inflateRawSync(bytes.subarray(start, start + Number(packed)));
    expect([content.length, crc32(content)]).toEqual([size, sum]);
    found.set(bytes.toString('utf8', at + 46, at + 46 + length), content);
    at += 46 + length;
  }
  return found;
}

describe('the archive', () => {
  it('has every file, packed, and says how far it is', async () => {
    const noise = Buffer.alloc(FOLD_BYTES * 2 + 3, 0);
    let state = 1;
    for (let at = 0; at < noise.length; at += 1) {
      state = (state * 48271) % 2147483647;
      noise[at] = state & 0xff;
    }
    // A browser reads a file in pieces; here each part of a blob is one.
    const pieces = Array.from({ length: Math.ceil(noise.length / 65_536) }, (_none, at) =>
      noise.subarray(at * 65_536, (at + 1) * 65_536),
    );
    const files = [
      { path: 'index.html', file: new Blob(['a'.repeat(5000)]) },
      { path: 'ü/empty', file: new Blob([]) },
      { path: 'noise.bin', file: new Blob(pieces) },
    ];
    const said: [number, number][] = [];
    const blobs = vi.spyOn(globalThis, 'Blob');
    const made = await bundle(files, (...now) => said.push(now));
    // The noise does not wait in the memory for its end: it is folded twice, and then there is the whole.
    const largest = blobs.mock.calls.map(([parts]) =>
      [...(parts ?? [])].reduce(
        (sum, part) => sum + (ArrayBuffer.isView(part) ? part.byteLength : 0),
        0,
      ),
    );
    expect(largest.filter((size) => size >= FOLD_BYTES)).toHaveLength(2);
    expect(Math.max(...largest)).toBeLessThan(FOLD_BYTES * 1.5);
    blobs.mockRestore();
    expect(made.kind).toBe('packed');
    const content = await unpack((made as { archive: Blob }).archive);
    expect([...content.keys()]).toEqual(['index.html', 'ü/empty', 'noise.bin']);
    expect(content.get('index.html')?.toString()).toBe('a'.repeat(5000));
    expect(content.get('noise.bin')?.equals(noise)).toBe(true);
    const total = 5000 + noise.length;
    expect((made as { archive: Blob }).archive.size).toBeLessThan(total + 5000);
    expect(said.length).toBeLessThanOrEqual(100);
    expect(said.length).toBeGreaterThan(20);
    expect(said.every(([now, all], at) => now > (said[at - 1]?.[0] ?? 0) && all === total)).toBe(
      true,
    );
    expect(said.at(-1)?.[0]).toBeGreaterThan(total * 0.98);
  });

  it('says every hundredth part, and never more than all', async () => {
    const hundred = new Blob(Array.from({ length: 100 }, () => 'x'));
    const said: number[] = [];
    await bundle([{ path: 'a', file: hundred }], (now) => said.push(now));
    expect(said).toEqual(Array.from({ length: 100 }, (_none, at) => at + 1));
    // The file has grown since it was picked.
    const grown = new Blob(['xx', 'xx']);
    Object.defineProperty(grown, 'size', { value: 2 });
    said.length = 0;
    await bundle([{ path: 'a', file: grown }], (now) => said.push(now));
    expect(said).toEqual([2]);
  });

  it('is made in one worker', async () => {
    const files = [{ path: 'index.html', file: new Blob(['x']) }];
    const load = (): Promise<unknown> => import('../src/account/upload/bundle-worker.ts');
    const replies = await talkToWorker(load, [{ type: 'run', id: 1, input: files }], 2);
    expect(replies).toMatchObject([
      { type: 'progress', id: 1, progress: { completed: 1, total: 1 } },
      { type: 'result', id: 1, output: { kind: 'packed' } },
    ]);
    const started: { readonly url: string; readonly options: unknown }[] = [];
    vi.stubGlobal(
      'Worker',
      class extends EventTarget {
        constructor(url: URL, options: unknown) {
          super();
          started.push({ url: url.href, options });
        }
        postMessage(): void {
          // Never answers.
        }
        terminate(): void {
          // Nothing to stop.
        }
      },
    );
    const runner = createBundleRunner();
    const jobs = [runner.run(files), runner.run(files)];
    runner.terminate();
    const ends = await Promise.allSettled(jobs);
    expect(ends.map(({ status }) => status)).toEqual(['rejected', 'rejected']);
    expect(started).toEqual([
      { url: expect.stringContaining('/bundle-worker.ts') as string, options: { type: 'module' } },
    ]);
  });

  it('names the file that the browser cannot read', async () => {
    const broken = new Blob(['x']);
    vi.spyOn(broken, 'stream').mockImplementation(
      () =>
        new ReadableStream({
          start: (controller) => {
            controller.error(new Error('gone'));
          },
        }),
    );
    const files = [
      { path: 'index.html', file: new Blob(['x']) },
      { path: 'a/b', file: broken },
    ];
    await expect(bundle(files, vi.fn())).resolves.toEqual({ kind: 'unreadable', path: 'a/b' });
  });

  it('says when it is too much for one archive, and hides no other error', async () => {
    const build = vi.mocked(buildZip);
    build.mockImplementationOnce(() => {
      throw new ZipLimitError('large');
    });
    await expect(bundle([], vi.fn())).resolves.toEqual({ kind: 'too-large' });
    build.mockImplementationOnce(() => {
      throw new RangeError('other');
    });
    await expect(bundle([], vi.fn())).rejects.toThrow(new RangeError('other'));
  });
});
