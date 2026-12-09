import type { TaskContext } from '@stuffcloud/tools';
import { OUTPUT_FORMATS, type OutputFormat } from '../../images/formats.ts';
import { DPIS, MAX_RENDER_PAGES } from './limits.ts';
import { renderPages, type RenderDeps } from './render.ts';
import type { RenderInput, RenderOutput } from './types.ts';

function isPageList(value: unknown): value is number[] {
  return (
    Array.isArray(value) &&
    value.length >= 1 &&
    value.length <= MAX_RENDER_PAGES &&
    value.every(
      (page, at) =>
        Number.isSafeInteger(page) &&
        (page as number) >= 0 &&
        (at === 0 || (page as number) > (value[at - 1] as number)),
    )
  );
}

/** What arrives through `postMessage` is only typed by trust: check its shape before using it. */
export function isRenderInput(value: unknown): value is RenderInput {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const { file, pages, dpi, format, quality } = value as Readonly<Record<string, unknown>>;
  return (
    file instanceof Blob &&
    isPageList(pages) &&
    DPIS.includes(dpi as number) &&
    OUTPUT_FORMATS.includes(format as OutputFormat) &&
    Number.isInteger(quality) &&
    (quality as number) >= 1 &&
    (quality as number) <= 100
  );
}

/** The work of the worker: draws the pages and saves them as pictures. */
export function createRenderTask(
  deps: RenderDeps,
): (input: RenderInput, context: TaskContext) => Promise<RenderOutput> {
  return (input, context) => renderPages(input, deps, context);
}
