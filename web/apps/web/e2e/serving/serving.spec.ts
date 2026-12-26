import type { Page } from '@playwright/test';
import { expect, test } from './stack.ts';

// What docs/security/hosting.md promises, in the browsers that have to keep it. The headers themselves are
// tested in tests/serving; here every refusal has a counterpart that works, so that none passes for another reason.

const SESSION = '__Host-stuffcloud-session';

/** Loads `address` with an element, as a page can from anywhere; what became of it. */
const embed = (page: Page, tag: 'img' | 'script', address: string): Promise<string> =>
  page.evaluate(
    ([name, src]) =>
      new Promise<string>((done) => {
        const element = document.createElement(name);
        element.onload = (): void => {
          done('loaded');
        };
        element.onerror = (): void => {
          done('refused');
        };
        element.src = src;
        document.body.append(element);
      }),
    [tag, address] as const,
  );

/** Asks for `address` from the page, with the cookies it can send. */
const request = (page: Page, address: string, mode: RequestMode): Promise<string> =>
  page.evaluate(
    ([url, how]) =>
      fetch(url, { mode: how, credentials: 'include' }).then(
        (answer) => `${answer.type} ${String(answer.status)}`,
        () => 'refused',
      ),
    [address, mode] as const,
  );

test('a site reaches neither the app nor another site', async ({ context, page, serving }) => {
  const { app, lan } = serving;
  await context.addCookies([
    { name: SESSION, value: 'made-up', url: app, secure: true, httpOnly: true },
  ]);
  await page.goto(`${lan('garden')}/`);
  await expect(page).toHaveTitle('the script ran');

  expect(await request(page, '/second.html', 'cors')).toBe('basic 200');
  for (const address of [`${app}/api/v1/from-a-site`, `${app}/`, `${lan('blog')}/second.html`]) {
    for (const mode of ['cors', 'no-cors'] as const) {
      expect(await request(page, address, mode), `${mode} ${address}`).toBe('refused');
    }
  }

  // The policy of a site lets it load from other servers. That these refuse is their own header.
  for (const [tag, file] of [
    ['img', 'picture.svg'],
    ['script', 'script.js'],
  ] as const) {
    expect(await embed(page, tag, `/${file}`), file).toBe('loaded');
    expect(await embed(page, tag, `${lan('blog')}/${file}`), `${file} of a site`).toBe('refused');
    expect(await embed(page, tag, `${app}/assets/${file}`), `${file} of the app`).toBe('refused');
  }

  // Nothing went out with `fetch`, and the app itself is there and has its cookie.
  await page.goto(`${app}/`);
  expect(await request(page, '/api/v1/from-the-app', 'cors')).toBe('basic 200');
  const received = await serving.received();
  expect(received.filter(({ target }) => target === '/api/v1/from-a-site')).toEqual([]);
  expect(received.find(({ target }) => target === '/api/v1/from-the-app')?.cookie).toBe(
    `${SESSION}=made-up`,
  );
});

test('a site can neither read nor replace the cookie of the app', async ({
  context,
  page,
  serving,
}) => {
  const { app, lan } = serving;
  await context.addCookies([{ name: SESSION, value: 'made-up', url: app, secure: true }]);
  // The page sets one of its own, and one with the name of the app's: for itself, and for the whole domain.
  // It sees the two that are its own, and nothing of the app.
  await page.goto(`${lan('garden')}/cookies.html`);
  await expect(page).toHaveTitle(`own=1; ${SESSION}=forged`);

  await page.goto(`${app}/`);
  await request(page, '/api/v1/cookie', 'cors');
  const received = await serving.received();
  expect(received.find(({ target }) => target === '/api/v1/cookie')?.cookie).toBe(
    `${SESSION}=made-up`,
  );
});

test('neither the app nor another site can be framed by a site', async ({ page, serving }) => {
  const { app, lan } = serving;
  const refusals: string[] = [];
  page.on('console', (message) => {
    if (message.text().includes('frame-ancestors')) {
      refusals.push(message.text());
    }
  });
  await page.goto(`${lan('garden')}/`);
  const frame = (address: string): Promise<void> =>
    page.evaluate((src) => {
      const element = document.createElement('iframe');
      element.src = src;
      document.querySelector('iframe')?.remove();
      document.body.append(element);
    }, address);
  await frame('/second.html');
  await expect(page.frameLocator('iframe').getByRole('heading', { level: 1 })).toBeVisible();
  expect(refusals).toEqual([]);
  for (const [index, address] of [`${lan('blog')}/second.html`, `${app}/`].entries()) {
    await frame(address);
    // The browser says so itself. The page it shows in the frame instead is not one that a test can look into.
    await expect.poll(() => refusals.length, address).toBe(index + 1);
  }
});

test('a site has no hold on a window of the app', async ({ page, serving }) => {
  const { app, lan } = serving;
  await page.goto(`${lan('garden')}/`);
  const open = async (address: string): Promise<boolean> => {
    const [popup] = await Promise.all([
      page.waitForEvent('popup'),
      page.evaluate((url) => {
        Object.assign(globalThis, { opened: window.open(url) });
      }, address),
    ]);
    await popup.getByRole('heading', { level: 1 }).waitFor();
    const opener = await popup.evaluate(() => window.opener !== null);
    const closed = await page.evaluate(
      () => (globalThis as unknown as { opened: Window }).opened.closed,
    );
    // One without the other would be half a hold.
    expect(closed).toBe(!opener);
    await popup.close();
    return opener;
  };
  expect(await open('/second.html')).toBe(true);
  expect(await open(`${app}/`)).toBe(false);
  expect(await open(`${lan('blog')}/second.html`)).toBe(false);
});

test('a site cannot install a service worker, by any name', async ({ page, serving }) => {
  const { app, lan } = serving;
  const install = (script: string): Promise<string> =>
    page.evaluate(async (address) => {
      const how = await navigator.serviceWorker.register(address).then(
        () => 'installed',
        () => 'refused',
      );
      const found = await navigator.serviceWorker.getRegistrations();
      return `${how}, ${String(found.length)}`;
    }, script);
  // The browser would do it: the app has one.
  await page.goto(`${app}/`);
  expect(await install('/sw.js')).toBe('installed, 1');
  for (const site of [lan('garden'), lan('leaflet')]) {
    await page.goto(`${site}/`);
    for (const script of ['/sw.js', '/script.js']) {
      expect(await install(script), `${site}${script}`).toBe('refused, 0');
    }
  }
  // It is a file like any other for everybody else.
  await page.goto(`${lan('garden')}/`);
  expect(await request(page, '/sw.js', 'cors')).toBe('basic 200');
});

test('no script runs on a site without an account', async ({ page, serving }) => {
  await page.goto(`${serving.lan('leaflet')}/`);
  await expect(page.getByRole('heading', { name: 'Welcome' })).toBeVisible();
  await expect(page).toHaveTitle('before');
  expect(await embed(page, 'script', '/script.js')).toBe('refused');
  expect(await embed(page, 'img', '/picture.svg')).toBe('loaded');
});

for (const listener of ['lan', 'tunnel'] as const) {
  test(`the warning comes once for each visit to a public site (${listener})`, async ({
    context,
    page,
    serving,
  }) => {
    const site = `${serving[listener]('public')}/`;
    const warning = page.getByRole('link', { name: 'Continue' });
    const welcome = page.getByRole('heading', { name: 'Welcome' });

    await page.goto(site);
    await expect(warning).toBeVisible();
    await expect(welcome).toHaveCount(0);
    await warning.click();
    await expect(welcome).toBeVisible();
    // Neither inside the site nor when the page is loaded again.
    await page.getByRole('link', { name: 'Second page' }).click();
    await expect(page.getByRole('heading', { name: 'Second page' })).toBeVisible();
    await page.getByRole('link', { name: 'Back to the start' }).click();
    await expect(welcome).toBeVisible();
    await page.reload();
    await expect(welcome).toBeVisible();

    // A link from another site is a new visit, and so is an address that is typed.
    await page.goto(`${serving.lan('garden')}/`);
    await page.evaluate((address) => {
      const link = document.createElement('a');
      link.href = address;
      link.textContent = 'Over there';
      document.body.append(link);
    }, site);
    await page.getByRole('link', { name: 'Over there' }).click();
    await expect(warning).toBeVisible();
    const other = await context.newPage();
    await other.goto(`${site}second.html`);
    await expect(other.getByRole('link', { name: 'Continue' })).toBeVisible();
  });
}

test('a site that is not public is not there through the tunnel', async ({ page, serving }) => {
  expect((await page.goto(`${serving.tunnel('garden')}/`))?.status()).toBe(404);
  expect((await page.goto(`${serving.tunnel('stuff')}/`))?.status()).toBe(404);
  await expect(page.getByRole('heading', { name: 'Nothing here' })).toBeVisible();
});

test('nothing in a text runs, loads or sends', async ({ page, serving }) => {
  // Every payload sets the title.
  const site = `${serving.lan('text')}/`;
  await page.goto(`${serving.lan('garden')}/attacks.html`);
  await expect(page).toHaveTitle('attacked');
  const title = "</title></h1><script>document.title='attacked'</script>";
  const asked: string[] = [];
  const refused: string[] = [];
  page.on('request', (request) => asked.push(request.url()));
  page.on('dialog', (dialog) => {
    asked.push(`dialog ${dialog.message()}`);
    void dialog.dismiss();
  });
  page.on('console', (message) => refused.push(message.text()));
  page.on('pageerror', (error) => refused.push(error.message));
  await page.goto(site);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(title);
  await expect(page.locator('section')).toHaveCount(15);

  const found = await page.evaluate(() => {
    const all = [...document.querySelectorAll('*')];
    return {
      elements: [...new Set(all.map((element) => element.localName))],
      foreign: all.filter((element) => element.namespaceURI !== 'http://www.w3.org/1999/xhtml')
        .length,
      attributes: [...new Set(all.flatMap((element) => element.getAttributeNames()))].sort(),
      protocols: [...new Set([...document.links].map((link) => link.protocol))],
    };
  });
  for (const element of ['script', 'img', 'iframe', 'object', 'form', 'input', 'base', 'link']) {
    expect(found.elements).not.toContain(element);
  }
  expect(found.foreign).toBe(0);
  expect(found.attributes).toEqual(
    // prettier-ignore
    ['aria-label', 'aria-labelledby', 'charset', 'class', 'content', 'dir', 'href', 'http-equiv', 'id', 'lang', 'name', 'rel', 'start'],
  );
  expect(found.protocols).toEqual(['https:']);

  // With the mouse over everything and every link in focus.
  for (const link of await page.locator('main a').all()) {
    await link.hover();
    await link.focus();
  }
  await expect(page).toHaveTitle(title);
  // The styles of the page count, although its policy allows no others.
  const colour = (selector: string): Promise<string> =>
    page
      .locator(selector)
      .first()
      .evaluate((element) => getComputedStyle(element).color);
  expect(await colour('pre .s')).not.toBe(await colour('pre'));
  // The policies had nothing of the text to refuse, so nothing depends on them. What the browsers say by themselves: Chromium does
  // not know one name in the headers of every site, Firefox asks for the icon of a page that has none.
  const known = /Unrecognized feature: 'bluetooth'|\(img-src\) at https:\/\/[^/]+\/favicon\.ico /;
  expect(refused.filter((message) => !known.test(message))).toEqual([]);
  expect(asked.filter((address) => address !== site && !address.endsWith('/favicon.ico'))).toEqual(
    [],
  );
});

test('no script of a text runs before its site is one with files', async ({ page, serving }) => {
  for (const [site, title] of [
    ['unconverted', 'the file ran'],
    ['converted', 'before'],
    ['converted-pictures', 'before'],
  ] as const) {
    await page.goto(`${serving.lan(site)}/`);
    await expect(page, site).toHaveTitle(title);
    await page.getByRole('heading', { name: 'Welcome' }).click();
    await expect(page, site).toHaveTitle(site === 'unconverted' ? 'the click ran' : 'before');
    await page.goto(`${serving.lan(site)}/app.js`);
    const type = await page.evaluate(() => document.contentType);
    expect(type === 'text/plain', `${site}: ${type}`).toBe(site !== 'unconverted');
  }
});

test('the raw files of a text are shown as text, whatever they are called', async ({
  page,
  serving,
}) => {
  await page.goto(`${serving.lan('text')}/`);
  const links = await page
    .getByRole('link', { name: 'Raw text' })
    .evaluateAll((found) => found.map((link) => (link as HTMLAnchorElement).href));
  expect(links).toHaveLength(15);
  for (const link of links) {
    await page.goto(link);
    expect(await page.evaluate(() => document.contentType), link).toBe('text/plain');
    await expect(page).not.toHaveTitle('attacked');
    await expect(page.locator('body')).toContainText('<script>');
  }
});

for (const { site, shown } of [
  { site: 'pictures', shown: true },
  { site: 'forbidden', shown: false },
  { site: 'unguarded', shown: true },
] as const) {
  test(`a text loads pictures from https and nothing else (${site})`, async ({ page, serving }) => {
    const address = `${serving.lan(site)}/`;
    const picture = '<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>';
    const asked: { type: string; url: string; referrer: string | undefined }[] = [];
    // No request leaves the test: every server it may ask is this one.
    await page.route(
      (url) => url.origin !== new URL(address).origin,
      async (route) => {
        const request = route.request();
        const headers = await request.allHeaders();
        asked.push({
          type: request.resourceType(),
          url: request.url(),
          referrer: headers['referer'],
        });
        await route.fulfill({ contentType: 'image/svg+xml', body: picture });
      },
    );
    await page.goto(address);
    const images = page.locator('main img');
    expect(await images.count()).toBeGreaterThan(0);
    for (const image of await images.all()) {
      await expect(image).toHaveAttribute('src', /^https:/);
      await expect(image).toHaveAttribute('loading', 'lazy');
      await image.scrollIntoViewIfNeeded();
      // Loaded or refused, it is done.
      await expect
        .poll(() => image.evaluate((element) => (element as HTMLImageElement).complete))
        .toBe(true);
      expect(
        await image.evaluate((element) => (element as HTMLImageElement).naturalWidth > 0),
      ).toBe(shown);
    }
    expect(asked.length > 0).toBe(shown);
    for (const { type, url, referrer } of asked) {
      expect(type).toBe('image');
      expect(url).toMatch(/^https:/);
      expect(referrer).toBeUndefined();
    }
    await expect(page).not.toHaveTitle('attacked');
  });
}
