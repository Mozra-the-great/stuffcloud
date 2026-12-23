import type { AnyImageInfo } from './avif.ts';
import { creditsOf, decodeText, pickCredits, type Credits, type KeepCredits } from './credits.ts';
import { readExifCredits } from './exif-credits.ts';
import { readIptcCredits } from './iptc-credits.ts';
import { findBlocks } from './metadata-blocks.ts';
import { readXmpCredits } from './xmp-credits.ts';

const NOTHING = new Uint8Array(0);

/**
 * The wanted details of the picture `bytes`: each from the first place that names it, in the order
 * EXIF, XMP, IPTC, PNG text. Nothing is read when nothing is wanted.
 */
export function readCredits(
  bytes: Uint8Array,
  format: AnyImageInfo['format'],
  keep: KeepCredits,
): Credits {
  const blocks = findBlocks(bytes, format);
  const text = (kind: 'author' | 'copyright'): string[] => [
    decodeText(blocks.get(kind) ?? NOTHING),
  ];
  return pickCredits(
    [
      readExifCredits(blocks.get('exif') ?? NOTHING),
      readXmpCredits(blocks.get('xmp') ?? NOTHING),
      readIptcCredits(blocks.get('iptc') ?? NOTHING),
      creditsOf({ author: text('author'), copyright: text('copyright') }),
    ],
    keep,
  );
}
