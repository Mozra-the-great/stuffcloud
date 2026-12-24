import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

// The response headers of the app itself (page, `/assets/*`, `/sw.js`), read from the document that decides
// them: docs/security/hosting.md, section 6.5. Caddy gets the same set from `crates/core/src/headers.rs`, and a test there
// compares it with the same document. So the end-to-end suite and Lighthouse run under what is served.

const DOCUMENT = resolve(import.meta.dirname, '../../../../docs/security/hosting.md');

/** The lines of the code block `http headers:<id>` as header names and values. */
export function headerSet(document: string, id: string): Readonly<Record<string, string>> {
  const blocks = document.split(`\n\`\`\`http headers:${id}\n`);
  const [, block] = blocks;
  if (block === undefined || blocks.length !== 2) {
    throw new Error(`the document must have exactly one header set "${id}"`);
  }
  const set: Record<string, string> = {};
  for (const line of block.slice(0, block.indexOf('\n```')).split('\n')) {
    const colon = line.indexOf(': ');
    if (colon < 1) {
      throw new Error(`not a header line: ${line}`);
    }
    set[line.slice(0, colon)] = line.slice(colon + 2);
  }
  return set;
}

/** The header set of the app. */
export function appHeaders(): Readonly<Record<string, string>> {
  return headerSet(readFileSync(DOCUMENT, 'utf8').replaceAll('\r\n', '\n'), 'app');
}
