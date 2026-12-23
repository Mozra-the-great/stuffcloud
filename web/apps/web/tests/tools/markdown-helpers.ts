import { markdownToHtml } from '../../src/tools/markdown/parse.ts';
import { sanitiseHtml } from '../../src/tools/markdown/render.ts';

/** The sanitised HTML of a Markdown text: both halves of the pipeline in one call. The tool runs the first one in a worker. */
export function renderMarkdown(source: string): string {
  return sanitiseHtml(markdownToHtml(source));
}
