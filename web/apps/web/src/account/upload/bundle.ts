import { crc32 } from '../../pdf/crc32.ts';
import { buildZip, ZipLimitError, type ZipEntry } from '../../pdf/zip.ts';

/**
 * The files of a site as one ZIP archive, made in a worker (#52, ADR 0065). A file is read, summed and packed piece by
 * piece, and what comes out goes into blobs, which the browser keeps outside the memory of the page when there is
 * much of them. So the memory depends neither on the size of a file nor on that of the site.
 *
 * Everything is packed, pictures too: the server refuses some archives that have other archives in them as they are
 * (`ambiguous`), and what is sent is then what was read, also when a file changes on the disk meanwhile.
 */

/** A file with its path on the site. */
export interface SiteFile {
  readonly path: string;
  readonly file: Blob;
}

export type Bundle =
  | { readonly kind: 'packed'; readonly archive: Blob }
  /** The browser cannot read this file (any more). */
  | { readonly kind: 'unreadable'; readonly path: string }
  /** More than an archive can hold without the extension for large ones, 4 GiB. */
  | { readonly kind: 'too-large' };

/** The packed pieces become a blob when there are so many bytes of them. */
export const FOLD_BYTES = 4 * 1024 * 1024;

/** Collects pieces with little of them in the memory. */
async function fold(pieces: ReadableStream<Uint8Array<ArrayBuffer>>): Promise<Blob> {
  const folded: Blob[] = [];
  let open: Uint8Array<ArrayBuffer>[] = [];
  let bytes = 0;
  const reader = pieces.getReader();
  for (let next = await reader.read(); !next.done; next = await reader.read()) {
    open.push(next.value);
    bytes += next.value.length;
    if (bytes >= FOLD_BYTES) {
      folded.push(new Blob(open));
      open = [];
      bytes = 0;
    }
  }
  return new Blob([...folded, ...open]);
}

/** `read` hears of each piece of the content. */
async function pack({ path, file }: SiteFile, read: (bytes: number) => void): Promise<ZipEntry> {
  let sum = 0;
  let unpacked = 0;
  const summed = new TransformStream<Uint8Array<ArrayBuffer>, Uint8Array<ArrayBuffer>>({
    transform: (piece, controller) => {
      sum = crc32(piece, sum);
      unpacked += piece.length;
      read(piece.length);
      controller.enqueue(piece);
    },
  });
  const data = await fold(
    file.stream().pipeThrough(summed).pipeThrough(new CompressionStream('deflate-raw')),
  );
  return { name: path, data, size: data.size, crc32: sum, unpacked };
}

/** `progress` hears of the bytes that were read, of all bytes; at most a hundred times. */
export async function bundle(
  files: readonly SiteFile[],
  progress: (completed: number, total: number) => void,
): Promise<Bundle> {
  const total = files.reduce((sum, { file }) => sum + file.size, 0);
  const step = total / 100;
  let read = 0;
  let said = 0;
  const entries: ZipEntry[] = [];
  for (const one of files) {
    try {
      entries.push(
        await pack(one, (bytes) => {
          read += bytes;
          if (read - said >= step && read <= total) {
            said = read;
            progress(read, total);
          }
        }),
      );
    } catch {
      return { kind: 'unreadable', path: one.path };
    }
  }
  try {
    return { kind: 'packed', archive: buildZip(entries) };
  } catch (error: unknown) {
    if (error instanceof ZipLimitError) {
      return { kind: 'too-large' };
    }
    throw error;
  }
}
