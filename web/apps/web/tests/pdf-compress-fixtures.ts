import {
  concatTransformationMatrix,
  drawObject,
  PDFDocument,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFString,
  popGraphicsState,
  pushGraphicsState,
  StandardFonts,
} from 'pdf-lib';
import { encode } from 'jpeg-js';

/**
 * The fixed test set of the PDF compression spike (ADR 0022, issue #18): documents made by code,
 * from a seeded random generator, with nothing third-party in them. The same bytes come out on
 * every run, so the numbers of the ADR can be repeated.
 *
 *  - `scan`: pages that are one large JPEG each, noisy paper with lines of "text" and a
 *    "photograph", what a scanner or a phone app makes (default 300 dpi);
 *  - `text`: only text and links, in many small objects, no pictures;
 *  - `mixed`: text pages, a page with a photograph as JPEG, one with a Flate-coded RGB picture.
 */

/** Seeded random numbers (mulberry32): the same seed gives the same sequence everywhere. */
export function random(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

/** A picture as 8-bit RGBA, rows from the top. */
export interface Pixels {
  readonly width: number;
  readonly height: number;
  readonly data: Uint8Array;
}

function clamp(value: number): number {
  return value < 0 ? 0 : value > 255 ? 255 : Math.round(value);
}

/** Something near a normal distribution with a standard deviation of about `sigma`. */
function noise(next: () => number, sigma: number): number {
  return (next() + next() + next() - 1.5) * 2 * sigma;
}

function fill(
  pixels: Pixels,
  x: number,
  y: number,
  width: number,
  height: number,
  level: number,
): void {
  for (let row = Math.max(0, y); row < Math.min(pixels.height, y + height); row += 1) {
    for (let column = Math.max(0, x); column < Math.min(pixels.width, x + width); column += 1) {
      const at = (row * pixels.width + column) * 4;
      pixels.data[at] = level;
      pixels.data[at + 1] = level;
      pixels.data[at + 2] = level;
    }
  }
}

export interface ScanPictureOptions {
  readonly width: number;
  readonly height: number;
  readonly seed: number;
  /** Scale of the lines of text; 1 is a 10 pt text at 300 dpi. */
  readonly scale?: number;
  /** Add a grey-value "photograph" (a soft disc with grain) to the page. */
  readonly photograph?: boolean;
  /** Only grey values (R = G = B). */
  readonly gray?: boolean;
}

/**
 * A scanned page: warm paper with an uneven light, scanner grain (about 4 levels of noise),
 * lines of dark words made of strokes, and optionally a photograph. Large enough that a JPEG of it
 * is a megabyte at 300 dpi, noisy enough that it does not compress to nothing.
 */
export function scanPicture(options: ScanPictureOptions): Pixels {
  const { width, height, seed } = options;
  const scale = options.scale ?? 1;
  const next = random(seed);
  const pixels: Pixels = { width, height, data: new Uint8Array(width * height * 4) };
  const tilt = (next() - 0.5) * 18;
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const light = 244 - 10 * Math.hypot(x / width - 0.5, y / height - 0.5) + tilt * (x / width);
      const at = (y * width + x) * 4;
      const grain = noise(next, 4);
      pixels.data[at] = clamp(light + grain);
      pixels.data[at + 1] = clamp(light - 3 + (options.gray === true ? grain : noise(next, 4)));
      pixels.data[at + 2] = clamp(light - 9 + (options.gray === true ? grain : noise(next, 4)));
      pixels.data[at + 3] = 255;
    }
  }
  const stem = Math.max(2, Math.round(3 * scale));
  const letter = Math.max(8, Math.round(16 * scale));
  const line = Math.round(44 * scale);
  const margin = Math.round(width / 10);
  const top = Math.round(height / 12);
  const photoTop = options.photograph === true ? Math.round(height * 0.55) : height;
  for (let y = top; y < photoTop - line; y += line) {
    let x = margin;
    while (x < width - margin - letter * 8) {
      const letters = 2 + Math.floor(next() * 7);
      for (let n = 0; n < letters; n += 1) {
        const level = 30 + Math.floor(next() * 40);
        const tall = Math.round((16 + next() * 14) * scale);
        fill(pixels, x, y + Math.round(26 * scale) - tall, stem, tall, level);
        fill(pixels, x + stem, y + Math.round(24 * scale), letter - 2 * stem, stem, level);
        x += letter;
      }
      x += Math.round(18 * scale);
    }
  }
  if (options.photograph === true) {
    const centreX = width / 2;
    const centreY = photoTop + (height - photoTop) / 2;
    const radius = Math.min(width / 2 - margin, (height - photoTop) / 2 - 10);
    for (let y = Math.floor(centreY - radius); y < centreY + radius; y += 1) {
      for (let x = Math.floor(centreX - radius); x < centreX + radius; x += 1) {
        const distance = Math.hypot(x - centreX, y - centreY) / radius;
        if (distance <= 1) {
          const at = (y * width + x) * 4;
          const base = 220 - 150 * distance * distance + 25 * Math.sin(x / 37) * Math.cos(y / 53);
          pixels.data[at] = clamp(base + noise(next, 6));
          pixels.data[at + 1] = clamp(base * (options.gray === true ? 1 : 0.9) + noise(next, 6));
          pixels.data[at + 2] = clamp(base * (options.gray === true ? 1 : 0.75) + noise(next, 6));
        }
      }
    }
  }
  return pixels;
}

/** The pixels as a JPEG file (the encoder of jpeg-js, baseline, 4:2:0). */
export function jpegOf(pixels: Pixels, quality: number): Uint8Array<ArrayBuffer> {
  const { data } = encode(
    { width: pixels.width, height: pixels.height, data: pixels.data },
    quality,
  );
  return new Uint8Array(data);
}

export interface ScanOptions {
  readonly pages: number;
  /** Pixels of one page picture. */
  readonly width: number;
  readonly height: number;
  /** Resolution of the scan: the page is `width / dpi` inches wide. */
  readonly dpi: number;
  /** JPEG quality of the scanner, 1 to 100. */
  readonly quality: number;
  readonly seed?: number;
  readonly gray?: boolean;
  readonly photograph?: boolean;
}

/** A PDF of `pages` scanned pages, each one JPEG that covers the page, with an invisible text layer. */
export async function makeScanPdf(options: ScanOptions): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  const font = await document.embedFont(StandardFonts.Helvetica);
  const pageWidth = (options.width / options.dpi) * 72;
  const pageHeight = (options.height / options.dpi) * 72;
  for (let index = 0; index < options.pages; index += 1) {
    const pixels = scanPicture({
      width: options.width,
      height: options.height,
      seed: (options.seed ?? 1) * 1000 + index,
      scale: options.dpi / 300,
      photograph: options.photograph ?? index % 2 === 1,
      ...(options.gray === undefined ? {} : { gray: options.gray }),
    });
    const image = await document.embedJpg(jpegOf(pixels, options.quality));
    const page = document.addPage([pageWidth, pageHeight]);
    page.drawImage(image, { x: 0, y: 0, width: pageWidth, height: pageHeight });
    page.drawText(`Scanned page ${String(index + 1)}`, { x: 20, y: 20, size: 8, font, opacity: 0 });
  }
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

/** The scan-heavy file of the spike: five 300 dpi pages (2.2 megapixels each) of a small page size. */
export const SCAN_HEAVY: ScanOptions = {
  pages: 5,
  width: 1240,
  height: 1748,
  dpi: 300,
  quality: 90,
  seed: 7,
};

const WORDS =
  'stuffcloud keeps every file in the browser so nothing leaves your device while tools merge split rotate protect and compress documents'.split(
    ' ',
  );

/** Lines of text and a link on every page: many small objects, content streams, no picture. */
export async function makeTextPdf(pages: number, seed = 3): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  const font = await document.embedFont(StandardFonts.TimesRoman);
  const next = random(seed);
  for (let index = 0; index < pages; index += 1) {
    const page = document.addPage([595, 842]);
    for (let line = 0; line < 48; line += 1) {
      const words = Array.from({ length: 9 }, () => WORDS[Math.floor(next() * WORDS.length)]);
      page.drawText(words.join(' '), { x: 50, y: 800 - line * 16, size: 11, font });
    }
    const link = document.context.register(
      document.context.obj({
        Type: 'Annot',
        Subtype: 'Link',
        Rect: [50, 780, 200, 795],
        Border: [0, 0, 0],
        A: { S: 'URI', URI: PDFString.of('https://example.org/') },
      }),
    );
    page.node.set(PDFName.of('Annots'), document.context.obj([link]));
  }
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

/** A picture of `width` x `height` pixels as the raw 8-bit RGB a PDF stores in a Flate stream. */
export function rawRgb(pixels: Pixels): Uint8Array<ArrayBuffer> {
  const raw = new Uint8Array(pixels.width * pixels.height * 3);
  for (let at = 0, to = 0; at < pixels.data.length; at += 4, to += 3) {
    raw[to] = pixels.data[at] ?? 0;
    raw[to + 1] = pixels.data[at + 1] ?? 0;
    raw[to + 2] = pixels.data[at + 2] ?? 0;
  }
  return raw;
}

/** Puts an image XObject on `page` at the given place and size (in points). Returns its object number. */
export function placeImage(
  document: PDFDocument,
  pageIndex: number,
  name: string,
  image: ReturnType<PDFDocument['context']['register']>,
  box: { readonly x: number; readonly y: number; readonly width: number; readonly height: number },
): void {
  const page = document.getPage(pageIndex);
  page.node.setXObject(PDFName.of(name), image);
  page.pushOperators(
    pushGraphicsState(),
    concatTransformationMatrix(box.width, 0, 0, box.height, box.x, box.y),
    drawObject(name),
    popGraphicsState(),
  );
}

/** An image XObject of raw RGB pixels, Flate-coded (what a program that exports a picture without JPEG writes). */
export function flateImage(
  document: PDFDocument,
  pixels: Pixels,
): ReturnType<PDFDocument['context']['register']> {
  return document.context.register(
    document.context.flateStream(rawRgb(pixels), {
      Type: 'XObject',
      Subtype: 'Image',
      Width: pixels.width,
      Height: pixels.height,
      ColorSpace: 'DeviceRGB',
      BitsPerComponent: 8,
    }),
  );
}

/** Two text pages, a page with a photograph as JPEG and a page with the same kind of picture as a Flate-coded RGB image. */
export async function makeMixedPdf(): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  const font = await document.embedFont(StandardFonts.Helvetica);
  const next = random(11);
  for (let index = 0; index < 2; index += 1) {
    const page = document.addPage([595, 842]);
    for (let line = 0; line < 30; line += 1) {
      const words = Array.from({ length: 8 }, () => WORDS[Math.floor(next() * WORDS.length)]);
      page.drawText(words.join(' '), { x: 50, y: 790 - line * 20, size: 12, font });
    }
  }
  const photo = scanPicture({ width: 1000, height: 700, seed: 21, photograph: true, scale: 1.5 });
  const jpeg = await document.embedJpg(jpegOf(photo, 90));
  const jpegPage = document.addPage([595, 842]);
  jpegPage.drawText('A photograph', { x: 50, y: 800, size: 14, font });
  jpegPage.drawImage(jpeg, { x: 50, y: 400, width: 495, height: 346 });
  const flat = scanPicture({ width: 700, height: 500, seed: 22, photograph: true, scale: 1 });
  const flatPage = document.addPage([595, 842]);
  flatPage.drawText('A figure', { x: 50, y: 800, size: 14, font });
  placeImage(document, 3, 'Fig1', flateImage(document, flat), {
    x: 50,
    y: 400,
    width: 495,
    height: 353,
  });
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}

/** A picture of a PDF as the file stores it. */
export interface StoredImage {
  /** Bytes of the stream in the file. */
  readonly bytes: number;
  /** The filter names, `/DCTDecode` or `/FlateDecode`, `none` for a stream without one. */
  readonly filter: string;
  readonly width: number;
  readonly height: number;
}

/** Every `Subtype /Image` stream of the PDF. */
export async function imagesOf(bytes: Uint8Array): Promise<readonly StoredImage[]> {
  const document = await PDFDocument.load(bytes, { updateMetadata: false });
  const found: StoredImage[] = [];
  for (const [, object] of document.context.enumerateIndirectObjects()) {
    if (
      object instanceof PDFRawStream &&
      object.dict.get(PDFName.of('Subtype')) === PDFName.of('Image')
    ) {
      const filter = object.dict.get(PDFName.of('Filter'));
      const width = object.dict.get(PDFName.of('Width'));
      const height = object.dict.get(PDFName.of('Height'));
      found.push({
        bytes: object.getContentsSize(),
        filter: filter === undefined ? 'none' : filter.toString(),
        width: width instanceof PDFNumber ? width.asNumber() : 0,
        height: height instanceof PDFNumber ? height.asNumber() : 0,
      });
    }
  }
  return found;
}

/** A one-page PDF with `count` photographs of 300 x 300 pixels as JPEG, each drawn 1.5 inches wide: small enough for UI tests, large enough that every preset shrinks them. */
export async function makePhotoPdf(count = 1, signed = false): Promise<Uint8Array<ArrayBuffer>> {
  const document = await PDFDocument.create();
  document.addPage([595, 842]);
  for (let index = 0; index < count; index += 1) {
    const photo = scanPicture({
      width: 300,
      height: 300,
      seed: 40 + index,
      scale: 1,
      photograph: true,
    });
    const image = await document.embedJpg(jpegOf(photo, 92));
    placeImage(document, 0, `Photo${String(index)}`, image.ref, {
      x: 20,
      y: 20 + index * 120,
      width: 108,
      height: 108,
    });
  }
  if (signed) {
    document.catalog.set(
      PDFName.of('SigDict'),
      document.context.register(document.context.obj({ ByteRange: [0, 1, 2, 3] })),
    );
  }
  return new Uint8Array(await document.save({ useObjectStreams: false }));
}
