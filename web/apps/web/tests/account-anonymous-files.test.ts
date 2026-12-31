import { Blob as NodeBlob, File as NodeFile } from 'node:buffer';
import { deflateRawSync } from 'node:zlib';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chosenOf, type Picked } from '../src/account/anonymous/chosen.ts';
import { unzip, type Unzipped } from '../src/account/anonymous/unzip.ts';
import { i18n } from '../src/i18n/index.ts';
import { crc32 } from '../src/pdf/crc32.ts';

// What somebody chose for a site without an account (#54): an archive is taken apart in the browser.

const MOST = { bytes: 100, files: 3, folders: 3 };

beforeEach(() => {
  i18n.setLocale('en');
  // Those of jsdom cannot be read as a stream.
  vi.stubGlobal('Blob', NodeBlob);
  vi.stubGlobal('File', NodeFile);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

interface Part {
  readonly name: string | Uint8Array;
  readonly content?: string;
  readonly packed?: boolean;
  /** Numbers of the list that are not those of the content. */
  readonly size?: number;
  readonly crc?: number;
  readonly method?: number;
  readonly flags?: number;
  /** The kind of file for Unix, such as `0o120777`. */
  readonly mode?: number;
  readonly extra?: number;
  readonly start?: number;
  /** The first bytes of the header before the file. */
  readonly mark?: number;
}

interface End {
  readonly count?: number;
  readonly here?: number;
  readonly comment?: string;
  readonly after?: string;
  /** Bytes that belong to no entry, at the end of the list. */
  readonly gap?: number;
  /** How far the start of the list is from where the end says. */
  readonly off?: number;
}

/** An archive with mistakes, which no program for archives writes. */
function zip(
  parts: readonly Part[],
  { count, here, comment = '', after = '', gap = 0, off = 0 }: End = {},
): Blob {
  const before: Buffer[] = [];
  const list: Buffer[] = [];
  let at = 0;
  for (const part of parts) {
    const { content = 'x', packed = false, flags = 0, mode = 0, extra = 0 } = part;
    const name = Buffer.from(part.name);
    const bytes = Buffer.from(content);
    const data = packed ? deflateRawSync(bytes) : bytes;
    const local = Buffer.alloc(30 + name.length + extra);
    local.writeUInt32LE(part.mark ?? 0x04034b50, 0);
    local.writeUInt16LE(name.length, 26);
    local.writeUInt16LE(extra, 28);
    name.copy(local, 30);
    const row = Buffer.alloc(46 + name.length + extra + 1);
    row.writeUInt32LE(0x02014b50, 0);
    row.writeUInt16LE(flags, 8);
    row.writeUInt16LE(part.method ?? (packed ? 8 : 0), 10);
    row.writeUInt32LE(part.crc ?? crc32(bytes), 16);
    row.writeUInt32LE(data.length, 20);
    row.writeUInt32LE(part.size ?? bytes.length, 24);
    row.writeUInt16LE(name.length, 28);
    row.writeUInt16LE(extra, 30);
    row.writeUInt16LE(1, 32);
    row.writeUInt16LE(mode, 40);
    row.writeUInt32LE(part.start ?? at, 42);
    name.copy(row, 46);
    before.push(local, data);
    list.push(row);
    at += local.length + data.length;
  }
  list.push(Buffer.alloc(gap));
  const rows = Buffer.concat(list);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(here ?? parts.length, 8);
  end.writeUInt16LE(count ?? parts.length, 10);
  end.writeUInt32LE(rows.length, 12);
  end.writeUInt32LE(at + off, 16);
  end.writeUInt16LE(comment.length, 20);
  return new Blob([Uint8Array.from(Buffer.concat([...before, rows, end])), comment, after]);
}

async function contentOf(found: Unzipped): Promise<unknown> {
  return found.kind === 'files'
    ? Object.fromEntries(
        await Promise.all(found.files.map(async ({ path, file }) => [path, await file.text()])),
      )
    : found;
}
const fault = (reason: string, entry?: string): object => ({ kind: 'fault', reason, entry });

describe('an archive', () => {
  it('gives its files, packed or not, without folders and what systems leave behind', async () => {
    const archive = zip(
      [
        { name: 'site/', content: '' },
        { name: 'site/index.html', content: 'Hello '.repeat(10), packed: true, extra: 5 },
        { name: 'site/ä.txt', content: 'plain', mode: 0o100644 },
        { name: 'site/.DS_Store', content: 'y'.repeat(500), flags: 1 },
        { name: '__MACOSX/site/x', content: 'y'.repeat(500) },
        { name: 'site/empty', content: '', packed: true },
        { name: 'site/css/', content: '', mode: 0o040755 },
      ],
      { comment: 'made by hand' },
    );
    expect(await contentOf(await unzip(archive, MOST))).toEqual({
      'site/index.html': 'Hello '.repeat(10),
      'site/ä.txt': 'plain',
      'site/empty': '',
    });
    expect(await contentOf(await unzip(zip([]), MOST))).toEqual({});
  });

  it('is read from its end, whatever is before it or in its comment', async () => {
    const most = { ...MOST, bytes: 100_000 };
    const parts = [{ name: 'a', content: 'x'.repeat(80_000) }, { name: 'b' }];
    for (const comment of ['', 'c'.repeat(0xffff), `PK\u0005\u0006${'\0'.repeat(30)}`]) {
      const found = await contentOf(await unzip(zip(parts, { comment }), most));
      expect(found).toEqual({ a: 'x'.repeat(80_000), b: 'x' });
    }
  });

  it('can have as much as a site, and not more', async () => {
    const all = [{ name: 'a', content: 'x'.repeat(98) }, { name: 'b' }, { name: 'c' }];
    expect(await contentOf(await unzip(zip(all), MOST))).toMatchObject({ c: 'x' });
    expect(await unzip(zip([...all, { name: 'd', content: '' }]), MOST)).toEqual(fault('too-much'));
    expect(await unzip(zip([{ name: 'a', content: 'x'.repeat(101) }]), MOST)).toEqual(
      fault('too-much'),
    );
  });

  it.each<readonly [string, Blob | (() => Blob), object]>([
    ['no archive', () => new Blob(['x'.repeat(100)]), fault('unreadable')],
    ['nothing', () => new Blob([]), fault('unreadable')],
    ['more behind it', () => zip([{ name: 'a' }], { after: 'x' }), fault('unreadable')],
    ['several parts', () => zip([{ name: 'a' }], { here: 0 }), fault('unreadable')],
    ['a list elsewhere', () => zip([{ name: 'a' }], { off: 1 }), fault('unreadable')],
    ['fewer than it says', () => zip([{ name: 'a' }], { count: 2, here: 2 }), fault('unreadable')],
    ['more than it says', () => zip([{ name: 'a' }], { count: 0, here: 0 }), fault('unreadable')],
    ['no entry', () => zip([{ name: 'a' }], { count: 2, here: 2, gap: 60 }), fault('unreadable')],
    ['a password', () => zip([{ name: 'a', flags: 0x801 }]), fault('encrypted', 'a')],
    ['a link', () => zip([{ name: 'a', mode: 0o120777 }]), fault('link', 'a')],
    ['no UTF-8', () => zip([{ name: Uint8Array.of(0x61, 0xff) }]), fault('name', 'a�')],
    ['a root', () => zip([{ name: '/a' }]), fault('name', '/a')],
    ['an empty folder name', () => zip([{ name: 'a//b' }]), fault('name', 'a//b')],
    ['a name twice', () => zip([{ name: 'a' }, { name: 'a' }]), fault('duplicate', 'a')],
    [
      'another method',
      () => zip([{ name: 'a', packed: true, method: 12 }]),
      fault('unreadable', 'a'),
    ],
    ['another checksum', () => zip([{ name: 'a', crc: 1 }]), fault('unreadable', 'a')],
    [
      'less than it says',
      () => zip([{ name: 'a', packed: true, size: 2 }]),
      fault('unreadable', 'a'),
    ],
    [
      'no DEFLATE',
      () => zip([{ name: 'a', content: '\u0007\u0007', method: 8 }]),
      fault('unreadable', 'a'),
    ],
    ['no header', () => zip([{ name: 'a', start: 1 }]), fault('unreadable', 'a')],
    ['another header', () => zip([{ name: 'a', mark: 1 }]), fault('unreadable', 'a')],
    ['a header outside', () => zip([{ name: 'a', start: 100_000 }]), fault('unreadable', 'a')],
  ])('is refused: %s', async (_what, make, said) => {
    expect(await unzip(typeof make === 'function' ? make() : make, MOST)).toEqual(said);
  });

  it('never gives more than its list says', async () => {
    const archive = zip([{ name: 'a', content: 'x'.repeat(5_000_000), packed: true, size: 90 }]);
    expect(archive.size).toBeLessThan(10_000);
    const stopped = vi.spyOn(ReadableStreamDefaultReader.prototype, 'cancel');
    expect(await unzip(archive, MOST)).toEqual(fault('unreadable', 'a'));
    expect(stopped).toHaveBeenCalledTimes(1);
    stopped.mockRestore();
  });
});

describe('what was chosen', () => {
  const files = (...paths: readonly string[]): Picked => ({
    kind: 'files',
    files: paths.map((path) => ({ path, file: new Blob(['x']) })),
  });
  const chosen = async (picked: Picked): Promise<unknown> => {
    const found = await chosenOf(picked, MOST);
    return found.kind === 'files' ? found.files.map(({ path }) => path) : found.text();
  };
  const archive = (...names: readonly string[]): Picked => ({
    kind: 'archive',
    archive: new File([zip(names.map((name) => ({ name })))], 'site.zip'),
  });

  it('is unwrapped, so that the first page is at the top', async () => {
    expect(await chosen(files('index.html', 'css/a.css'))).toEqual(['index.html', 'css/a.css']);
    expect(await chosen(files('dist/index.html', 'dist/a.css'))).toEqual(['index.html', 'a.css']);
    expect(await chosen(files('dist/index.html', '.gitkeep'))).toEqual(['index.html']);
    expect(await chosen(archive('index.html'))).toEqual(['index.html']);
    expect(await chosen(archive('site/dist/index.html', 'site/dist/a'))).toEqual([
      'index.html',
      'a',
    ]);
  });

  it('is no site with a mistake', async () => {
    expect(await chosen({ kind: 'unreadable', path: 'garden' })).toMatch(
      /^The browser cannot read garden/,
    );
    expect(await chosen(files('a.html'))).toMatch(/^There is no index\.html at the top/);
    // Also what would lead out of the address of the version.
    expect(await chosen(files('index.html', '../../x'))).toMatch(/begin with a dot/);
    expect(await chosen(archive('index.html', '../x'))).toMatch(/begin with a dot/);
    expect(await chosen(files('index.html', 'a', 'b', 'c'))).toBe(
      'There are 4 files. A site can have 3.',
    );
    expect(await chosen({ kind: 'archive', archive: new File(['x'], 'a.zip') })).toMatch(
      /^This is no ZIP archive that this page can read/,
    );
    expect(await chosen(archive('index.html', 'a', 'a'))).toMatch(
      /^Two files have the same name.* It is about: a$/,
    );
    expect(await chosen(archive('index.html', 'a', 'b', 'c'))).toMatch(
      /^There is too much in the archive: too many files, or too much content\.$/,
    );
  });
});
