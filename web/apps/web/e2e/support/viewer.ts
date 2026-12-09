import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import * as pdfjsWorker from 'pdfjs-dist/legacy/build/pdf.worker.mjs';

/**
 * Other programs that read a PDF, to check the files the tools write: pdf.js (what Firefox uses; it
 * shares no code with the qpdf the tools run) in this process, and Poppler's `pdftotext` when it is
 * installed. A tool that says "this file asks for the password" is believed only when they agree.
 */

export interface Opened {
  readonly pages: number;
  /** The text of the first page. */
  readonly text: string;
  /** pdf.js permission flags, `null` when the file has none (nothing is withheld). */
  readonly permissions: number[] | null;
  readonly info: Record<string, unknown>;
}

/** pdf.js's `PasswordException` codes. */
export const NEED_PASSWORD = 1;
export const WRONG_PASSWORD = 2;

/** Opens `bytes` with pdf.js; throws what pdf.js throws (a password exception has a `code`). */
export async function openWithPdfJs(bytes: Uint8Array, password?: string): Promise<Opened> {
  (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker = pdfjsWorker;
  const task = getDocument({
    data: Uint8Array.from(bytes),
    ...(password === undefined ? {} : { password }),
    useWasm: false,
    verbosity: 0,
    disableFontFace: true,
  });
  try {
    const document = await task.promise;
    const page = await document.getPage(1);
    const content = await page.getTextContent();
    const permissions = await document.getPermissions();
    const { info } = await document.getMetadata();
    return {
      pages: document.numPages,
      text: content.items.map((item) => ('str' in item ? item.str : '')).join(''),
      permissions: permissions === null ? null : Array.from(permissions),
      info: info as Record<string, unknown>,
    };
  } finally {
    await task.destroy();
  }
}

/** The code of the password exception pdf.js throws for `bytes`, or `undefined` when it opens. */
export async function passwordCode(
  bytes: Uint8Array,
  password?: string,
): Promise<number | undefined> {
  try {
    await openWithPdfJs(bytes, password);
    return undefined;
  } catch (error: unknown) {
    if (
      typeof error === 'object' &&
      error !== null &&
      'code' in error &&
      typeof error.code === 'number'
    ) {
      return error.code;
    }
    throw error;
  }
}

/** Whether Poppler's `pdftotext` is on the path. */
export function hasPoppler(): boolean {
  return spawnSync('pdftotext', ['-v'], { encoding: 'utf8' }).error === undefined;
}

/** The text `pdftotext` makes of `bytes` (its first page), or `undefined` when it refuses the file (a missing or wrong password). */
export function popplerText(bytes: Uint8Array, password?: string): string | undefined {
  const directory = mkdtempSync(join(tmpdir(), 'stuffcloud-poppler-'));
  try {
    const path = join(directory, 'file.pdf');
    writeFileSync(path, bytes);
    const result = spawnSync(
      'pdftotext',
      ['-f', '1', '-l', '1', ...(password === undefined ? [] : ['-upw', password]), path, '-'],
      { encoding: 'utf8' },
    );
    return result.status === 0 ? result.stdout.trim() : undefined;
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}
