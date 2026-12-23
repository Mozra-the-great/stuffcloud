import type { Page } from '@playwright/test';
import { ALICE, INVITATION, RESET_LINK } from '../support/account-api.ts';
import { expect, test } from '../support/fixtures.ts';
import {
  cacheNames,
  serveBuildCopy,
  waitForServiceWorker,
  type BuildCopy,
} from '../support/service-worker.ts';

// The secret of an invitation or reset link (#141, ADR 0029): it arrives in the fragment, and from there it
// goes into the body of one request and nowhere else. The tests run against their own copy of the build, so
// the log of the server shows what the page, the browser and the service worker really sent.

const NEXT = 'another long phrase';

let copy: BuildCopy | undefined;

function server(): BuildCopy {
  if (copy === undefined) {
    throw new Error('the build copy is not running');
  }
  return copy;
}

test.use({
  // eslint-disable-next-line no-empty-pattern
  baseURL: async ({}, use) => {
    copy = await serveBuildCopy();
    await use(copy.origin);
    await copy.close();
    copy = undefined;
  },
  // eslint-disable-next-line no-empty-pattern
  serverLog: async ({}, use) => {
    await use(() => server().requests());
  },
});

interface Case {
  readonly name: string;
  readonly path: string;
  readonly fragment: string;
  readonly secret: string;
  readonly operation: string;
  readonly submit: (page: Page) => Promise<void>;
}

const CASES: readonly Case[] = [
  {
    name: 'an invitation',
    path: '/register',
    fragment: `#invitation=${INVITATION}`,
    secret: INVITATION,
    operation: '/api/v1/auth/register',
    submit: async (page) => {
      await page.getByLabel('Login name', { exact: true }).fill(ALICE.login);
      await page.getByLabel('E-mail address', { exact: true }).fill(ALICE.email);
      await fillNew(page);
      await page.getByRole('button', { name: 'Create account' }).click();
      await expect(page.getByRole('heading', { level: 1, name: 'Account' })).toBeFocused();
    },
  },
  {
    name: 'a reset link',
    path: '/password-reset',
    fragment: `#token=${RESET_LINK}`,
    secret: RESET_LINK,
    operation: '/api/v1/auth/password-reset',
    submit: async (page) => {
      await fillNew(page);
      await page.getByRole('button', { name: 'Set the new password' }).click();
      await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    },
  },
];

async function fillNew(page: Page): Promise<void> {
  await page.getByLabel('New password', { exact: true }).fill(NEXT);
  await page.getByLabel('Repeat the new password', { exact: true }).fill(NEXT);
}

/** Everything a script, an extension or a person at the browser finds of the page. */
async function traces(page: Page): Promise<string> {
  const names = await cacheNames(page);
  return page.evaluate(async (caches_) => {
    const cached: string[] = [];
    for (const name of caches_) {
      const cache = await caches.open(name);
      for (const request of await cache.keys()) {
        cached.push(request.url, (await (await cache.match(request))?.text()) ?? '');
      }
    }
    return JSON.stringify([
      window.location.href,
      window.history.state,
      document.referrer,
      document.title,
      document.documentElement.outerHTML,
      Object.entries(window.localStorage),
      Object.entries(window.sessionStorage),
      (await indexedDB.databases()).map((database) => database.name),
      performance.getEntriesByType('resource').map((entry) => entry.name),
      cached,
    ]);
  }, names);
}

for (const { name, path, fragment, secret, operation, submit } of CASES) {
  test(`the secret of ${name} goes into one request and nowhere else`, async ({
    page,
    api,
    net,
  }) => {
    const messages: string[] = [];
    page.on('console', (message) => messages.push(message.text()));
    // The worker is in control before the link is opened: it sees the navigation.
    await page.goto('/');
    await waitForServiceWorker(page);
    await page.goto(`${path}${fragment}`);
    await expect(page.getByLabel('New password', { exact: true })).toBeVisible();
    expect(page.url()).toBe(`${server().origin}${path}`);
    expect(await traces(page)).not.toContain(secret);

    // Requests from the page while it holds the secret: what the browser adds to them has none of it.
    await submit(page);
    expect(await traces(page)).not.toContain(secret);

    // "Back" does not bring it back.
    await page.goBack();
    await expect(
      page.getByRole('heading', { level: 1, name: 'Your stuff, in your cloud.' }),
    ).toBeVisible();
    expect(page.url()).not.toContain(secret);

    const carrying = net.requests.filter((request) => request.body?.includes(secret) === true);
    expect(carrying.map((request) => [request.method, new URL(request.url).pathname])).toEqual([
      ['POST', operation],
    ]);
    for (const request of net.requests) {
      const url = new URL(request.url);
      expect(`${url.pathname}${url.search}`).not.toContain(secret);
      expect(JSON.stringify(request.headers)).not.toContain(secret);
    }
    // What reached the server, the service worker's requests included.
    expect(server().requests().length).toBeGreaterThan(0);
    for (const request of server().requests()) {
      expect(request.target).not.toContain(secret);
      expect(JSON.stringify(request.headers)).not.toContain(secret);
      expect(request.body.includes(secret)).toBe(false);
    }
    expect(messages.join('\n')).not.toContain(secret);
    expect(api.writes()).toHaveLength(1);
  });

  test(`${name} is gone after a reload, and a second link in the same tab works`, async ({
    page,
    api,
  }) => {
    const ready = page.getByLabel('New password', { exact: true });
    await page.goto(`${path}${fragment}`);
    await expect(ready).toBeVisible();
    await page.reload();
    await expect(page.getByRole('link', { name: /sign.in/i }).last()).toBeVisible();
    await expect(ready).toHaveCount(0);
    // The address differs in the fragment only, so the browser does not load the page again.
    await page.goto(`${path}${fragment}`);
    await expect(ready).toBeVisible();
    expect(page.url()).toBe(`${server().origin}${path}`);
    expect(await traces(page)).not.toContain(secret);
    expect(api.writes()).toEqual([]);
  });
}
