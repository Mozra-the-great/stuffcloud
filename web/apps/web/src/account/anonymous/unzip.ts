import { crc32 } from '../../pdf/crc32.ts';
import type { SiteFile } from '../upload/bundle.ts';
import { isLeftOut } from '../upload/check.ts';
import type { ArchiveFault } from '../upload/site.ts';
import type { Files } from '../usage/usage.ts';

/**
 * Takes a ZIP archive apart in the browser (#54): the server takes no archives for a site without an account, only files. It
 * is stricter than a program for archives, because it has to read what the person sees in theirs: the list at the end counts, the
 * parts before the files have to agree with it, and what is not understood is refused. Nothing is unpacked before the list says
 * that all of it fits into a site, and nothing gives more than the list says.
 */

export type Unzipped =
  | { readonly kind: 'files'; readonly files: readonly SiteFile[] }
  | {
      readonly kind: 'fault';
      readonly reason: ArchiveFault;
      /** The entry that it is about. */
      readonly entry: string | undefined;
    };

const END = 0x06054b50;
const CENTRAL = 0x02014b50;
const LOCAL = 0x04034b50;
const END_BYTES = 22;
const CENTRAL_BYTES = 46;
const LOCAL_BYTES = 30;
/** The longest comment at the end. */
const COMMENT = 0xffff;
const ENCRYPTED = 1;
const STORED = 0;
const DEFLATED = 8;
/** The kinds of files that Unix knows, in the upper half of the attributes; zero: the program did not say. */
const KIND = 0xf000;
const FOLDER = 0x4000;
const PLAIN = 0x8000;

class Fault extends Error {
  readonly reason: ArchiveFault;
  readonly entry: string | undefined;

  constructor(reason: ArchiveFault, entry?: string) {
    super(reason);
    this.reason = reason;
    this.entry = entry;
  }
}

interface Entry {
  readonly path: string;
  readonly method: number;
  readonly crc: number;
  readonly packed: number;
  readonly size: number;
  /** Where its local header is. */
  readonly start: number;
}

const viewOf = async (part: Blob): Promise<DataView<ArrayBuffer>> =>
  new DataView(await part.arrayBuffer());

/** The list of the entries, and how many there are. */
async function listOf(
  archive: Blob,
): Promise<readonly [list: DataView<ArrayBuffer>, count: number]> {
  const from = Math.max(0, archive.size - END_BYTES - COMMENT);
  const tail = await viewOf(archive.slice(from));
  let at = tail.byteLength - END_BYTES;
  // The one whose comment goes just to the end of the archive.
  while (
    at >= 0 &&
    (tail.getUint32(at, true) !== END ||
      tail.getUint16(at + 20, true) !== tail.byteLength - at - END_BYTES)
  ) {
    at -= 1;
  }
  if (at < 0) {
    throw new Fault('unreadable');
  }
  const count = tail.getUint16(at + 10, true);
  const bytes = tail.getUint32(at + 12, true);
  const start = tail.getUint32(at + 16, true);
  // Also an archive in several parts and one with the extension for large ones: their numbers do not fit together here.
  if (tail.getUint16(at + 8, true) !== count || start + bytes !== from + at) {
    throw new Fault('unreadable');
  }
  return [await viewOf(archive.slice(start, start + bytes)), count];
}

function nameOf(bytes: Uint8Array<ArrayBuffer>): string {
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    // An older program with an alphabet that it does not name.
    throw new Fault('name', new TextDecoder().decode(bytes));
  }
}

/** The files of the list, without those that the server leaves out of an archive too. */
function entriesOf(list: DataView<ArrayBuffer>, count: number): readonly Entry[] {
  const entries: Entry[] = [];
  let at = 0;
  for (let left = count; left > 0; left -= 1) {
    if (list.getUint32(at, true) !== CENTRAL) {
      throw new Fault('unreadable');
    }
    const nameBytes = list.getUint16(at + 28, true);
    const path = nameOf(new Uint8Array(list.buffer, at + CENTRAL_BYTES, nameBytes));
    const kind = (list.getUint32(at + 38, true) >>> 16) & KIND;
    if (![0, FOLDER, PLAIN].includes(kind)) {
      throw new Fault('link', path);
    }
    if (!path.endsWith('/') && !isLeftOut(path)) {
      if ((list.getUint16(at + 8, true) & ENCRYPTED) !== 0) {
        throw new Fault('encrypted', path);
      }
      // `a//b` and `/a`: a name that is none, and an address that means something else.
      if (path.split('/').includes('')) {
        throw new Fault('name', path);
      }
      entries.push({
        path,
        method: list.getUint16(at + 10, true),
        crc: list.getUint32(at + 16, true),
        packed: list.getUint32(at + 20, true),
        size: list.getUint32(at + 24, true),
        start: list.getUint32(at + 42, true),
      });
    }
    at += CENTRAL_BYTES + nameBytes + list.getUint16(at + 30, true) + list.getUint16(at + 32, true);
  }
  if (at !== list.byteLength) {
    throw new Fault('unreadable');
  }
  return entries;
}

/** Not more than `size` bytes of it, and one piece. */
async function inflate(packed: Blob, size: number): Promise<Blob> {
  const pieces: Uint8Array<ArrayBuffer>[] = [];
  let bytes = 0;
  const reader = packed.stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
  for (let next = await reader.read(); !next.done; next = await reader.read()) {
    bytes += next.value.length;
    if (bytes > size) {
      await reader.cancel();
      break;
    }
    pieces.push(next.value);
  }
  return new Blob(pieces);
}

async function fileOf(archive: Blob, entry: Entry): Promise<SiteFile> {
  const { path, method, crc, packed, size, start } = entry;
  const head = await viewOf(archive.slice(start, start + LOCAL_BYTES));
  if (head.getUint32(0, true) !== LOCAL) {
    throw new Fault('unreadable', path);
  }
  const from = start + LOCAL_BYTES + head.getUint16(26, true) + head.getUint16(28, true);
  const content = archive.slice(from, from + packed);
  if (method !== STORED && method !== DEFLATED) {
    throw new Fault('unreadable', path);
  }
  const file = method === STORED ? content : await inflate(content, size);
  if (file.size !== size || crc32(new Uint8Array(await file.arrayBuffer())) !== crc) {
    throw new Fault('unreadable', path);
  }
  return { path, file };
}

/** The files of `archive`, which can be as much as `most`. */
export async function unzip(archive: Blob, most: Files): Promise<Unzipped> {
  let entry: string | undefined;
  try {
    const entries = entriesOf(...(await listOf(archive)));
    if (
      entries.length > most.files ||
      entries.reduce((sum, { size }) => sum + size, 0) > most.bytes
    ) {
      throw new Fault('too-much');
    }
    const names = new Set<string>();
    const files: SiteFile[] = [];
    for (const one of entries) {
      entry = one.path;
      if (names.has(one.path)) {
        throw new Fault('duplicate', one.path);
      }
      names.add(one.path);
      files.push(await fileOf(archive, one));
    }
    return { kind: 'files', files };
  } catch (error: unknown) {
    // Anything else is a number that leads out of the archive, content that is no DEFLATE, or a file that is gone.
    return error instanceof Fault
      ? { kind: 'fault', reason: error.reason, entry: error.entry }
      : { kind: 'fault', reason: 'unreadable', entry };
  }
}
