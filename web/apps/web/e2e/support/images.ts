import type { Page } from '@playwright/test';
import { PDFDocument, PDFName, decodePDFRawStream, type PDFRawStream } from 'pdf-lib';
import { orientationExif, segment } from '../../tests/image-fixtures.ts';
import type { Sample } from './files.ts';

/** Pictures for the image tools' specs: made in the browser or here, never committed. */

export interface Quadrants {
  /** CSS colours of the top-left, top-right, bottom-left and bottom-right quarter. */
  readonly colors: readonly [string, string, string, string];
}

/**
 * A real picture of `width` x `height` pixels, four coloured quarters, encoded by the browser as
 * `type` (a JPEG with some loss, a PNG, a WebP): what a photo or a screenshot is to the tool.
 */
export async function makePicture(
  page: Page,
  type: 'image/jpeg' | 'image/png' | 'image/webp',
  width: number,
  height: number,
  colors: Quadrants['colors'],
): Promise<Buffer> {
  const base64 = await page.evaluate(
    async ({ type, width, height, colors }) => {
      const canvas = document.createElement('canvas');
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext('2d');
      if (context === null) {
        throw new Error('no 2D context');
      }
      const halfWidth = width / 2;
      const halfHeight = height / 2;
      const spots: [number, number][] = [
        [0, 0],
        [halfWidth, 0],
        [0, halfHeight],
        [halfWidth, halfHeight],
      ];
      spots.forEach(([x, y], at) => {
        context.fillStyle = colors[at] ?? 'black';
        context.fillRect(x, y, halfWidth, halfHeight);
      });
      const blob = await new Promise<Blob | null>((resolve) => {
        canvas.toBlob(resolve, type, 0.95);
      });
      if (blob === null) {
        throw new Error(`the browser cannot encode ${type}`);
      }
      const data = new Uint8Array(await blob.arrayBuffer());
      let text = '';
      for (const byte of data) {
        text += String.fromCharCode(byte);
      }
      return btoa(text);
    },
    { type, width, height, colors },
  );
  return Buffer.from(base64, 'base64');
}

/** `jpeg` with the EXIF orientation tag `value` inserted right after the start marker. */
export function withOrientation(jpeg: Buffer, value: number): Buffer {
  const app1 = segment(0xe1, orientationExif(value));
  return Buffer.concat([jpeg.subarray(0, 2), app1, jpeg.subarray(2)]);
}

export function imageSample(name: string, mimeType: string, buffer: Buffer): Sample {
  return { name, mimeType, buffer };
}

export interface PdfPageFacts {
  readonly width: number;
  readonly height: number;
  /** Filter of the page's image (`DCTDecode` for a JPEG that went in untouched). */
  readonly filter: string;
  /** The stored bytes of the page's image. */
  readonly stored: Uint8Array;
  readonly imageWidth: number;
  readonly imageHeight: number;
  readonly hasMask: boolean;
}

/** What the PDF the tool made holds: one entry per page. */
export async function pdfPages(file: Uint8Array): Promise<PdfPageFacts[]> {
  const document = await PDFDocument.load(file);
  return document.getPages().map((page) => {
    const resources = document.context.lookup(page.node.Resources());
    const xobjects = (resources as unknown as { get(name: PDFName): unknown }).get(
      PDFName.of('XObject'),
    );
    const dict = document.context.lookup(xobjects as never) as unknown as {
      entries(): [PDFName, unknown][];
    };
    const [[, ref]] = dict.entries() as [[PDFName, unknown]];
    const image = document.context.lookup(ref as never) as PDFRawStream;
    const get = (key: string): string => image.dict.get(PDFName.of(key))?.toString() ?? '';
    return {
      width: page.getWidth(),
      height: page.getHeight(),
      filter: get('Filter').replace('/', ''),
      stored: image.contents,
      imageWidth: Number(get('Width')),
      imageHeight: Number(get('Height')),
      hasMask: get('SMask') !== '',
    };
  });
}

/** The raw RGB bytes of a Flate image of a page (what the tool stored for a PNG). */
export async function inflatedImage(file: Uint8Array, pageIndex: number): Promise<Uint8Array> {
  const document = await PDFDocument.load(file);
  const page = document.getPages()[pageIndex];
  if (page === undefined) {
    throw new Error('no such page');
  }
  const resources = document.context.lookup(page.node.Resources()) as unknown as {
    get(name: PDFName): unknown;
  };
  const xobjects = document.context.lookup(
    resources.get(PDFName.of('XObject')) as never,
  ) as unknown as {
    entries(): [PDFName, unknown][];
  };
  const [[, ref]] = xobjects.entries() as [[PDFName, unknown]];
  return decodePDFRawStream(document.context.lookup(ref as never) as PDFRawStream).decode();
}

/** Width and height of a PNG, JPEG or WebP picture the app made, read from its bytes in the browser. */
export async function pictureColors(
  page: Page,
  file: Buffer,
  points: readonly (readonly [number, number])[],
): Promise<{ width: number; height: number; colors: [number, number, number][] }> {
  return page.evaluate(
    async ({ base64, points }) => {
      const data = Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));
      const bitmap = await createImageBitmap(new Blob([data]));
      const canvas = document.createElement('canvas');
      canvas.width = bitmap.width;
      canvas.height = bitmap.height;
      const context = canvas.getContext('2d', { willReadFrequently: true });
      if (context === null) {
        throw new Error('no 2D context');
      }
      context.drawImage(bitmap, 0, 0);
      const colors = points.map(([fx, fy]): [number, number, number] => {
        const pixel = context.getImageData(
          Math.min(bitmap.width - 1, Math.floor(fx * bitmap.width)),
          Math.min(bitmap.height - 1, Math.floor(fy * bitmap.height)),
          1,
          1,
        ).data;
        return [pixel[0] ?? 0, pixel[1] ?? 0, pixel[2] ?? 0];
      });
      return { width: bitmap.width, height: bitmap.height, colors };
    },
    { base64: file.toString('base64'), points },
  );
}

/** A picture of seeded noise (every pixel its own colour): a photo's worth of detail, so that file sizes follow the quality. */
export async function makeNoisePicture(
  page: Page,
  type: 'image/jpeg' | 'image/png' | 'image/webp',
  width: number,
  height: number,
  seed: number,
): Promise<Buffer> {
  const base64 = await page.evaluate(
    async ({ type, width, height, seed }) => {
      const canvas = document.createElement('canvas');
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext('2d');
      if (context === null) {
        throw new Error('no 2D context');
      }
      const image = context.createImageData(width, height);
      let state = seed >>> 0;
      for (let at = 0; at < image.data.length; at += 4) {
        // A smooth gradient with seeded noise on top.
        state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
        const pixel = (at / 4) % width;
        image.data[at] = (pixel * 255) / width + (state >>> 24) / 8;
        image.data[at + 1] = (state >>> 16) & 0xff;
        image.data[at + 2] = (state >>> 8) & 0xff;
        image.data[at + 3] = 255;
      }
      context.putImageData(image, 0, 0);
      const blob = await new Promise<Blob | null>((resolve) => {
        canvas.toBlob(resolve, type, 0.95);
      });
      if (blob === null) {
        throw new Error(`the browser cannot encode ${type}`);
      }
      const data = new Uint8Array(await blob.arrayBuffer());
      let text = '';
      for (const byte of data) {
        text += String.fromCharCode(byte);
      }
      return btoa(text);
    },
    { type, width, height, seed },
  );
  return Buffer.from(base64, 'base64');
}
