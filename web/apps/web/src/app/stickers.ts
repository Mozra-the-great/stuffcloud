import type { CodeArt } from '@mozra-the-great/kern';
import type { StickerName } from '@stuffcloud/tools';
import { KERN_ART_DIR } from './kern-art.ts';

/** Vite resolves the glob at build time; each match is the hashed URL of the emitted file. */
const FILE_URLS: Readonly<Record<string, string>> = import.meta.glob<string>(
  '../../node_modules/@mozra-the-great/kern/assets/code/tool-stickers/sticker-*.svg',
  { query: '?url', import: 'default', eager: true },
);

/** URL of the emitted SVG of a kern sticker; throws when the file is missing from the build. */
export function stickerUrl(
  name: StickerName,
  urls: Readonly<Record<string, string>> = FILE_URLS,
): string {
  const url = urls[`${KERN_ART_DIR}/tool-stickers/sticker-${name}.svg`];
  if (url === undefined) {
    throw new Error(`sticker art for ${name} is missing: sticker-${name}.svg`);
  }
  return url;
}

/** kern's code art of a sticker (`tool-stickers/sticker-<name>`: its pixel grid); a test checks that kern has it for every sticker. */
export function stickerArt(name: StickerName): CodeArt {
  return `tool-stickers/sticker-${name}` as CodeArt;
}

/**
 * The whole number of CSS pixels per art pixel that brings a sticker of `rows` art rows closest to
 * `height` CSS pixels, at least one: a sticker is crisp or not drawn at all, never stretched.
 */
export function stickerScale(height: number, rows: number): number {
  return Math.max(1, Math.round(height / rows));
}
