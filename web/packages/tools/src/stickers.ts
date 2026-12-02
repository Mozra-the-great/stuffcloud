/**
 * The pixel stickers a tool manifest can name. The art and the catalogue are kern's (`Sticker`,
 * `STICKER_NAMES`, `assets/code/tool-stickers`; ADR 0014, #199); a test in `apps/web` keeps this
 * list and kern's equal in both directions. This package has no dependency on kern, so the names stay
 * a plain list here.
 */
export const STICKER_NAMES = [
  'base64',
  'burn',
  'colour',
  'cron',
  'diff',
  'download',
  'expiry',
  'hash',
  'img-background',
  'img-convert',
  'img-crop',
  'img-exif',
  'img-pixel',
  'img-resize',
  'json',
  'jwt',
  'lorem',
  'mac',
  'markdown',
  'password',
  'paste',
  'pdf-compress',
  'pdf-merge',
  'pdf-protect',
  'pdf-rotate',
  'pdf-split',
  'qr',
  'regex',
  'report',
  'shield',
  'site',
  'sql',
  'subnet',
  'textops',
  'timestamp',
  'trash',
  'units',
  'url',
  'useragent',
  'uuid',
  'xml',
  'yaml',
] as const;

export type StickerName = (typeof STICKER_NAMES)[number];

export function isStickerName(value: unknown): value is StickerName {
  return (STICKER_NAMES as readonly unknown[]).includes(value);
}
