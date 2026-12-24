import { chromium, firefox } from '@playwright/test';

// Starts one browser and closes it: `node e2e/check-browser.ts firefox`. CI runs it before the build and the
// tests. The system libraries of the browsers come from the runner image; when an image no longer has one, this
// says so once, in seconds, instead of every test failing. For Chromium with `CHROME_PATH` set (the job `lighthouse`) it
// starts that binary: Playwright itself runs its smaller headless build, not the Chromium that Lighthouse uses.
const name = process.argv[2];
const browserType = [chromium, firefox].find((type) => type.name() === name);
if (browserType === undefined) {
  throw new Error('usage: node e2e/check-browser.ts chromium|firefox');
}
const executablePath = browserType === chromium ? process.env['CHROME_PATH'] : undefined;
try {
  const browser = await browserType.launch({
    timeout: 30_000,
    ...(executablePath === undefined ? {} : { executablePath }),
  });
  const page = await browser.newPage();
  await page.setContent('<h1>ready</h1>');
  const width = await page
    .locator('h1')
    .evaluate((heading) => heading.getBoundingClientRect().width);
  if (width === 0) {
    throw new Error('the page has no layout');
  }
  process.stdout.write(`${browserType.name()} ${browser.version()} starts\n`);
  await browser.close();
} catch (error) {
  process.stdout.write(
    `::error::${browserType.name()} does not start on this runner image. If a system library is missing, add its package to this job (\`playwright install-deps --dry-run ${browserType.name()}\` lists candidates).\n`,
  );
  throw error;
}
