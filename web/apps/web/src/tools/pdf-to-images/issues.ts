import { i18n } from '../../i18n/index.ts';
import { t } from '../../i18n/tools/pdf-to-images.ts';
import { issueText } from '../../pdf/issues.ts';
import { formatBytes } from '../../pdf/format.ts';
import { FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
import { MAX_OUTPUT_BYTES } from './limits.ts';
import type { RenderOutput } from './types.ts';

/** The sentence for a job that did not succeed: what is wrong, and for a page problem which page. */
export function renderFailureText(
  output: Extract<RenderOutput, { ok: false }>,
  context: { readonly name: string; readonly dpi: number; readonly format: OutputFormat },
): string {
  const page = output.page === undefined ? undefined : output.page + 1;
  switch (output.issue) {
    case 'page-too-large':
      return t('pdf2img.issue.pageTooLarge', {
        page: page ?? 0,
        dpi: context.dpi,
        max: output.maxDpi ?? 0,
      });
    case 'format-unsupported':
      return t('pdf2img.issue.format', {
        format: FORMAT_INFO[context.format].extension.toUpperCase(),
      });
    case 'output-too-large':
      return t('pdf2img.issue.outputTooLarge', {
        size: formatBytes(MAX_OUTPUT_BYTES, i18n.locale),
      });
    case 'broken':
      return page === undefined
        ? issueText('broken', context.name)
        : t('pdf2img.issue.page', { page, name: context.name });
    case 'encrypted':
    case 'empty':
    case 'too-large':
    case 'out-of-memory':
      return issueText(output.issue, context.name);
  }
}
