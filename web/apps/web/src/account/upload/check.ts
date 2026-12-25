import type { Files } from '../usage/usage.ts';
import type { SiteFile } from './bundle.ts';

/**
 * What the server would refuse, said before anything is packed and sent (#52). It is no second set of rules: only what
 * is seen from the names and sizes at once, and what this passes the server still checks. The names that it leaves
 * out are those of `sort` in `crates/core/src/unzip.rs`; a test compares them.
 */

/** Left out as a file, wherever it lies. */
export const FOR_PROGRAMS: readonly string[] = ['.nojekyll', '.gitkeep', '.gitignore'];

/** Whether a file or a folder of this name is one that systems leave behind. */
function isRubbish(name: string): boolean {
  return (
    name === '__MACOSX' ||
    name === '.DS_Store' ||
    name.startsWith('._') ||
    /^(?:thumbs\.db|desktop\.ini)$/i.test(name)
  );
}

/** Whether the server leaves the file out, so that it counts for nothing. */
export function isLeftOut(path: string): boolean {
  const names = path.split('/');
  return FOR_PROGRAMS.includes(String(names.at(-1))) || names.some(isRubbish);
}

/** Whether a name in the path begins with a dot, and is none of those that are left out. */
export function isHidden(path: string): boolean {
  const names = path.split('/');
  const last = names.length - 1;
  return names.some(
    (name, at) =>
      name.startsWith('.') && !isRubbish(name) && !(at === last && FOR_PROGRAMS.includes(name)),
  );
}

export type Mistake =
  | { readonly kind: 'empty' }
  /** No page to begin with. */
  | { readonly kind: 'no-index' }
  /** Names that begin with a dot. */
  | { readonly kind: 'hidden'; readonly paths: readonly string[] }
  | { readonly kind: 'too-many'; readonly files: number }
  | { readonly kind: 'too-large'; readonly bytes: number };

/** Whether there is an `index.html` at the top, or directly in the one folder that everything lies in. */
function hasIndex(paths: readonly string[]): boolean {
  if (paths.includes('index.html')) {
    return true;
  }
  const page = paths.find((path) => /^[^/]+\/index\.html$/.test(path));
  const folder = page?.slice(0, page.indexOf('/') + 1);
  return folder !== undefined && paths.every((path) => path.startsWith(folder));
}

/** The first thing that is wrong with `files`; `undefined`: it is worth sending them. */
export function mistakeIn(files: readonly SiteFile[], most: Files): Mistake | undefined {
  const hidden = files.map(({ path }) => path).filter(isHidden);
  if (hidden.length > 0) {
    return { kind: 'hidden', paths: hidden };
  }
  const kept = files.filter(({ path }) => !isLeftOut(path));
  if (kept.length === 0) {
    return { kind: 'empty' };
  }
  if (!hasIndex(kept.map(({ path }) => path))) {
    return { kind: 'no-index' };
  }
  if (kept.length > most.files) {
    return { kind: 'too-many', files: kept.length };
  }
  const bytes = kept.reduce((sum, { file }) => sum + file.size, 0);
  return bytes > most.bytes ? { kind: 'too-large', bytes } : undefined;
}
