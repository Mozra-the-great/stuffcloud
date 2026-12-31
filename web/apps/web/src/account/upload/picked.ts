import type { SiteFile } from './bundle.ts';

/**
 * What somebody picked or dropped, as the files of a site (#52). There are two ways to a whole folder: the drop with
 * the File System Entries API, and the folder dialog of the browser, which needs no pointer.
 */

export type Selection =
  /** A ZIP archive that is sent as it is. */
  | { readonly kind: 'archive'; readonly archive: File }
  | { readonly kind: 'files'; readonly files: readonly SiteFile[] };

/** One more than the most files that an archive can have (`src/pdf/zip.ts`): nobody has to walk through more. */
export const MOST_READ = 0xffff;

/**
 * The files without the one folder that all of them lie in: who picks the folder `garden` means what is in it. The
 * server does the same with an archive, for one more folder (`dist` in it).
 */
export function withoutFolder(files: readonly SiteFile[]): readonly SiteFile[] {
  const [first] = files;
  if (first === undefined) {
    return files;
  }
  // Empty when the first one lies in no folder: then every path keeps all of its names.
  const folder = first.path.slice(0, first.path.indexOf('/') + 1);
  return files.every(({ path }) => path.startsWith(folder))
    ? files.map(({ path, file }) => ({ path: path.slice(folder.length), file }))
    : files;
}

/** What a dialog gave: one archive, some files, or a folder. */
export function selectionOf(picked: readonly File[]): Selection {
  const [first, ...others] = picked;
  if (first !== undefined && others.length === 0 && /\.zip$/i.test(first.name)) {
    return { kind: 'archive', archive: first };
  }
  const files = picked.map((file) => ({
    // Empty, and missing in a browser that knows no folders, for a file that was picked itself.
    path: file.webkitRelativePath || file.name,
    file,
  }));
  return { kind: 'files', files: withoutFolder(files) };
}

/** What was dropped. It has to be asked for while the event is handled: later the browser has forgotten it. */
export function entriesOf(items: Iterable<DataTransferItem>): readonly FileSystemEntry[] {
  return [...items].map((item) => item.webkitGetAsEntry()).filter((entry) => entry !== null);
}

/** Everything in a folder. The browser gives it in parts, and an empty one says that there is no more. */
async function contentOf(folder: FileSystemDirectoryEntry): Promise<readonly FileSystemEntry[]> {
  const reader = folder.createReader();
  const found: FileSystemEntry[] = [];
  for (;;) {
    const part = await new Promise<FileSystemEntry[]>((resolve, reject) => {
      reader.readEntries(resolve, reject);
    });
    if (part.length === 0) {
      return found;
    }
    found.push(...part);
  }
}

const isFile = (entry: FileSystemEntry): entry is FileSystemFileEntry => entry.isFile;

/** Walks through what was dropped; the path of what the browser cannot read, when there is such. */
export async function readDrop(
  dropped: readonly FileSystemEntry[],
  most = MOST_READ,
): Promise<Selection | { readonly kind: 'unreadable'; readonly path: string }> {
  const files: { readonly path: string; readonly file: File }[] = [];
  const open = [...dropped];
  // What a folder has is put at the end, and the loop comes to it there.
  for (const entry of open) {
    if (files.length === most) {
      break;
    }
    // It begins with a slash, for the top of what was dropped.
    const path = entry.fullPath.slice(1);
    try {
      if (isFile(entry)) {
        const file = await new Promise<File>((resolve, reject) => {
          entry.file(resolve, reject);
        });
        files.push({ path, file });
      } else {
        open.push(...(await contentOf(entry as FileSystemDirectoryEntry)));
      }
    } catch {
      return { kind: 'unreadable', path };
    }
  }
  const [first] = files;
  return dropped.length === 1 && first !== undefined && first.path === first.file.name
    ? selectionOf([first.file])
    : { kind: 'files', files: withoutFolder(files) };
}
