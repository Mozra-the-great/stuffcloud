import type { Page } from '@playwright/test';
import { appHeaders } from '../../scripts/app-headers.ts';
import { expect, test } from '../support/fixtures.ts';

// Every test of the suite runs under the header set of the app (docs/security/hosting.md, section 6.5) and fails when
// the Content-Security-Policy refused something to the page (fixture `refused`). Here: the set is really
// there, it stops what it should, and the check notices.

async function openHome(page: Page): Promise<void> {
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Your stuff, in your cloud.');
}

test('the page and its assets come with the header set of the app', async ({ page }) => {
  const answers = new Map<string, Readonly<Record<string, string>>>();
  page.on('response', (response) => {
    answers.set(new URL(response.url()).pathname, response.headers());
  });
  await openHome(page);
  const seen = [...answers].filter(([path]) => path === '/' || path.startsWith('/assets/'));
  expect(seen.length).toBeGreaterThan(2);
  for (const [path, headers] of seen) {
    for (const [name, value] of Object.entries(appHeaders())) {
      expect(headers[name.toLowerCase()], `${name} of ${path}`).toBe(value);
    }
  }
});

test('inline scripts, handlers and styles, eval and frames are refused, and noticed', async ({
  page,
  refused,
}) => {
  await openHome(page);
  const outline = await page.evaluate(() => {
    const marks: string[] = [];
    Object.assign(globalThis, { __marks: marks, __mark: (name: string) => marks.push(name) });
    const add = (html: string): void => {
      const box = document.createElement('div');
      box.innerHTML = html;
      document.body.append(box);
    };
    const script = document.createElement('script');
    script.textContent = "__mark('script')";
    document.body.append(script);
    add('<button id="handler" onclick="__mark(\'handler\')">x</button>');
    document.getElementById('handler')?.click();
    add('<style>body { outline: 1px solid }</style>');
    add('<iframe src="/"></iframe>');
    // A text as a timer is compiled like `eval`, but outside this function: the browser lets the code of a test use `eval`.
    // eslint-disable-next-line @typescript-eslint/no-implied-eval -- the point of the test: the policy must stop it
    setTimeout("__mark('eval')");
    return getComputedStyle(document.body).outlineStyle;
  });
  expect(outline).toBe('none');
  const directives = (): string[] =>
    [...new Set(refused.map((entry) => entry.split(' ')[0] ?? ''))].sort();
  await expect
    .poll(directives)
    .toEqual(['frame-src', 'script-src', 'script-src-attr', 'script-src-elem', 'style-src-elem']);
  refused.length = 0;
  expect(
    await page.evaluate(() => (globalThis as unknown as { __marks: string[] }).__marks),
  ).toEqual([]);
});

test('a document that is not on screen does not count', async ({ page, refused }) => {
  await openHome(page);
  await page.evaluate(() => {
    const scratch = document.implementation.createHTMLDocument('');
    const style = scratch.createElement('style');
    style.textContent = 'body {}';
    scratch.head.append(style);
  });
  // The next one counts, and comes after it.
  await page.evaluate(() => {
    const style = document.createElement('style');
    style.textContent = 'body {}';
    document.head.append(style);
  });
  await expect.poll(() => refused).toEqual(['style-src-elem inline']);
  refused.length = 0;
});
