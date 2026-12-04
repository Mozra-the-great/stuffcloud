import type { TaskContext } from '@stuffcloud/tools';
import { crc32 } from '../../pdf/crc32.ts';
import { fitsInputLimit } from '../../pdf/limits.ts';
import {
  closeDocument,
  issueOf,
  startDocument,
  type DocumentDeps,
  type Surface2d,
} from '../../pdf/thumbnails.ts';
import { FORMAT_INFO } from './formats.ts';
import { fitsRenderLimits, MAX_OUTPUT_BYTES, maxDpiFor } from './limits.ts';
import type { RenderedPage, RenderInput, RenderOutput } from './types.ts';

/**
 * PDF pages to pictures with pdf.js (Apache-2.0) on an `OffscreenCanvas` in a worker, saved by the
 * browser's own encoders. The page size is checked for every page before the first is drawn, so a
 * resolution that is too high fails at once instead of after minutes of work.
 */

/** A drawing surface that can also save itself; an `OffscreenCanvas` fits. */
export interface RenderCanvas extends Surface2d {
  convertToBlob(options: { type: string; quality?: number }): Promise<Blob>;
}

export interface RenderDeps extends DocumentDeps {
  createCanvas(width: number, height: number): RenderCanvas;
}

const WHITE = 'rgb(255,255,255)';

/** A PDF page is measured in points of 1/72 inch. */
const POINTS_PER_INCH = 72;

function pixelsOf(size: number): number {
  return Math.max(1, Math.round(size));
}

/**
 * Draws the pages of `input.pages` at `input.dpi` on a white ground and saves each as a picture of
 * `input.format`. Any page that cannot be drawn ends the job (a missing picture in a ZIP is worse
 * than an error that says which page).
 */
export async function renderPages(
  input: RenderInput,
  deps: RenderDeps,
  { progress }: Pick<TaskContext, 'progress'>,
): Promise<RenderOutput> {
  if (!fitsInputLimit(input.file.size)) {
    return { ok: false, issue: 'too-large' };
  }
  const open = startDocument(new Uint8Array(await input.file.arrayBuffer()), deps);
  const scale = input.dpi / POINTS_PER_INCH;
  const { mime, lossy } = FORMAT_INFO[input.format];
  // The page being looked at, to name it when something goes wrong.
  let current: number | undefined;
  try {
    const document = await open.task.promise;
    const sizes: { width: number; height: number }[] = [];
    for (const index of input.pages) {
      current = index;
      if (index >= document.numPages) {
        return { ok: false, issue: 'broken', page: index };
      }
      const page = await document.getPage(index + 1);
      const viewport = page.getViewport({ scale });
      const width = pixelsOf(viewport.width);
      const height = pixelsOf(viewport.height);
      if (!fitsRenderLimits(width, height)) {
        const base = page.getViewport({ scale: 1 });
        return {
          ok: false,
          issue: 'page-too-large',
          page: index,
          maxDpi: maxDpiFor(base.width, base.height),
        };
      }
      sizes.push({ width, height });
      page.cleanup();
    }
    const images: RenderedPage[] = [];
    let bytes = 0;
    for (const [at, index] of input.pages.entries()) {
      current = index;
      const { width, height } = sizes[at] as { width: number; height: number };
      const page = await document.getPage(index + 1);
      const canvas = deps.createCanvas(width, height);
      await page.render({
        canvasContext: canvas.getContext('2d') as CanvasRenderingContext2D,
        canvas: canvas as unknown as HTMLCanvasElement,
        viewport: page.getViewport({ scale }),
        background: WHITE,
      }).promise;
      const blob = await canvas.convertToBlob(
        lossy ? { type: mime, quality: input.quality / 100 } : { type: mime },
      );
      canvas.width = 0;
      canvas.height = 0;
      page.cleanup();
      if (blob.type !== mime) {
        return { ok: false, issue: 'format-unsupported' };
      }
      bytes += blob.size;
      if (bytes > MAX_OUTPUT_BYTES) {
        return { ok: false, issue: 'output-too-large' };
      }
      images.push({
        page: index,
        width,
        height,
        blob,
        crc32: crc32(new Uint8Array(await blob.arrayBuffer())),
      });
      progress(at + 1, input.pages.length);
    }
    return { ok: true, images };
  } catch (error: unknown) {
    const issue = issueOf(error);
    return current === undefined ? { ok: false, issue } : { ok: false, issue, page: current };
  } finally {
    await closeDocument(open);
  }
}
