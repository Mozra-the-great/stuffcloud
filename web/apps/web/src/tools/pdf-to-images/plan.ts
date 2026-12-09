import { t } from '../../i18n/tools/pdf-to-images.ts';
import { baseName } from '../../pdf/names.ts';
import { parseRanges } from '../../pdf/ranges.ts';
import { problemText } from '../../pdf/split-plan.ts';
import { FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
import { MAX_RENDER_PAGES } from './limits.ts';

export type PagesMode = 'all' | 'range';

export type PagePlan =
  | { readonly ok: true; readonly pages: readonly number[] }
  /** `message` is empty while the visitor has not typed anything yet. */
  | { readonly ok: false; readonly message: string };

/** The pages to draw (zero-based, ascending, each once), or the sentence that says what is wrong. */
export function planPages(mode: PagesMode, rangesText: string, pageCount: number): PagePlan {
  if (mode === 'all') {
    return pageCount > MAX_RENDER_PAGES
      ? { ok: false, message: t('pdf2img.tooMany', { max: MAX_RENDER_PAGES, count: pageCount }) }
      : { ok: true, pages: Array.from({ length: pageCount }, (_, index) => index) };
  }
  if (rangesText.trim() === '') {
    return { ok: false, message: '' };
  }
  const parsed = parseRanges(rangesText, pageCount);
  if (!parsed.ok) {
    return { ok: false, message: problemText(parsed.problem) };
  }
  const pages = new Set<number>();
  for (const { from, to } of parsed.ranges) {
    for (let page = from; page <= to; page += 1) {
      pages.add(page - 1);
    }
  }
  if (pages.size > MAX_RENDER_PAGES) {
    return {
      ok: false,
      message: t('pdf2img.tooMany', { max: MAX_RENDER_PAGES, count: pages.size }),
    };
  }
  return { ok: true, pages: [...pages].toSorted((a, b) => a - b) };
}

/** `report_page-03.png` of a PDF of `pageCount` pages: the number is padded so the names sort. */
export function imageName(
  fileName: string,
  page: number,
  pageCount: number,
  format: OutputFormat,
): string {
  const width = String(pageCount).length;
  return `${baseName(fileName)}_page-${String(page + 1).padStart(width, '0')}.${FORMAT_INFO[format].extension}`;
}
