import type { Page } from '@playwright/test';
import {
  ALICE,
  API_SECRET,
  INVITATION,
  NEXT_API_SECRET,
  RECOVERY_CODES,
  RESET_LINK,
  SMTP,
  SMTP_PASSWORD,
  TOTP_SECRET,
} from '../support/account-api.ts';
import { EDIT_SECRET } from '../support/mock-texts.ts';
import { expect, test } from '../support/fixtures.ts';
import type { RecordedRequest } from '../support/network.ts';
import { STUB_CREDENTIAL, stubPasskeys } from '../support/passkeys.ts';
import {
  cacheNames,
  serveBuildCopy,
  waitForServiceWorker,
  type BuildCopy,
} from '../support/service-worker.ts';

// The secret of an invitation or reset link (#141, ADR 0030): it arrives in the fragment, and from there it
// goes into the body of one request and nowhere else. The tests run against their own copy of the build, so
// the log of the server shows what the page, the browser and the service worker really sent.
// The secret of an authenticator app and the recovery codes (#347) are searched for in the same places: they
// arrive in an answer, are on the page while it shows them, and leave with it. The password of the mail server
// (#39, #152) is typed in: it goes into the body of the write, and nothing brings it back. The links and token
// secrets that are made in the admin area (#39) and for the own account (#418) are shown once, like the recovery codes.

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

/** Everything a script, an extension or a person at the browser finds of the page; `shown`: with its content. */
async function traces(page: Page, shown = true): Promise<string> {
  const names = await cacheNames(page);
  return page.evaluate(
    async ([caches_, content]) => {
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
        content ? document.documentElement.outerHTML : '',
        [...document.querySelectorAll('input')].map((input) => input.value),
        Object.entries(window.localStorage),
        Object.entries(window.sessionStorage),
        (await indexedDB.databases()).map((database) => database.name),
        performance.getEntriesByType('resource').map((entry) => entry.name),
        cached,
      ]);
    },
    [names, shown] as const,
  );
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

// The edit link of a text (ADR 0069) is asked for more than once, so its secret goes into a header: `Authorization`, of these requests only.
test('the secret of an edit link goes into the requests about its text and nowhere else', async ({
  page,
  api,
  net,
}) => {
  api.texts.list = [
    {
      address: 'garden.example.org',
      title: 'Notes',
      files: [{ name: 'notes.md', language: null, content: 'one' }],
      secret: EDIT_SECRET,
    },
  ];
  const messages: string[] = [];
  page.on('console', (message) => messages.push(message.text()));
  await page.goto('/');
  await waitForServiceWorker(page);
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  const content = page.getByLabel('Content', { exact: true });
  await expect(content).toHaveValue('one');
  expect(page.url()).toBe(`${server().origin}/edit`);
  expect(await traces(page)).not.toContain(EDIT_SECRET);
  await content.fill('two');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByText(/^Saved\./)).toBeVisible();
  expect(await traces(page)).not.toContain(EDIT_SECRET);

  // "Back" does not bring it back, and neither does "forward": the page has to be given the link again.
  await page.goBack();
  await expect(
    page.getByRole('heading', { level: 1, name: 'Your stuff, in your cloud.' }),
  ).toBeVisible();
  expect(await traces(page)).not.toContain(EDIT_SECRET);
  await page.goForward();
  await expect(page.getByText(/^Open the edit link that you were given/)).toBeVisible();
  await page.goto(`/edit#text=${EDIT_SECRET}`);
  await expect(content).toHaveValue('two');
  await page.reload();
  await expect(page.getByText(/^Open the edit link that you were given/)).toBeVisible();

  // `page` is the address of the page when it began to load; it is a note of the recorder and is not sent.
  const carrying = net.requests.filter((request) =>
    sent([{ ...request, page: undefined }]).includes(EDIT_SECRET),
  );
  expect(new Set(carrying.map(({ method, url }) => `${method} ${new URL(url).pathname}`))).toEqual(
    new Set(['GET /api/v1/edit-link/text', 'PUT /api/v1/edit-link/text']),
  );
  for (const { url, headers, body } of carrying) {
    expect(url).not.toContain(EDIT_SECRET);
    expect(body?.includes(EDIT_SECRET) ?? false).toBe(false);
    const names = Object.entries(headers)
      .filter(([, value]) => value.includes(EDIT_SECRET))
      .map(([name]) => name.toLowerCase());
    expect(names).toEqual(['authorization']);
  }
  // What reached the server of the page, the service worker's requests included.
  expect(server().requests().length).toBeGreaterThan(0);
  expect(JSON.stringify(server().requests())).not.toContain(EDIT_SECRET);
  expect(messages.join('\n')).not.toContain(EDIT_SECRET);
});

/** The secret and the codes in every form the page shows them. */
const ONCE: readonly string[] = [
  TOTP_SECRET,
  TOTP_SECRET.slice(0, 8),
  TOTP_SECRET.replace(/(.{4})(?=.)/g, '$1 ').slice(0, 9),
  ...RECOVERY_CODES,
];

/** Everything about the requests as text; a body is a buffer, which JSON would write as numbers. */
function sent(requests: readonly RecordedRequest[]): string {
  return JSON.stringify(
    requests.map((request) => ({ ...request, body: request.body?.toString('utf8') })),
  );
}

function expectNone(text: string): void {
  for (const secret of ONCE) {
    expect(text).not.toContain(secret);
  }
}

test('the secret of an authenticator app and the recovery codes leave with the page', async ({
  page,
  api,
  net,
}) => {
  api.signedIn = true;
  api.fresh = true;
  const messages: string[] = [];
  page.on('console', (message) => messages.push(message.text()));
  await page.goto('/');
  await waitForServiceWorker(page);
  await page.goto('/account/second-factor');
  const setUp = page.getByRole('button', { name: 'Set up' });
  const code = page.getByRole('textbox', { name: 'Code from your authenticator app' });
  await setUp.click();
  await expect(code).toBeVisible();
  // The search finds them where they are meant to be, and nowhere else.
  expect(await traces(page)).toContain(ONCE[2]);
  expectNone(await traces(page, false));

  // "Back" and "forward" do not bring the secret back.
  await page.goBack();
  await expect(
    page.getByRole('heading', { level: 1, name: 'Your stuff, in your cloud.' }),
  ).toBeVisible();
  expectNone(await traces(page));
  await page.goForward();
  await expect(page.getByRole('button', { name: 'Start the set-up again' })).toBeVisible();
  expectNone(await traces(page));

  await page.getByRole('button', { name: 'Start the set-up again' }).click();
  await code.fill(ALICE.code);
  await page.getByRole('button', { name: 'Turn on' }).click();
  await expect(page.getByRole('heading', { name: 'Save your recovery codes' })).toBeFocused();
  expect(await traces(page)).toContain(RECOVERY_CODES[0]);
  expectNone(await traces(page, false));
  const download = page.waitForEvent('download');
  await page.getByRole('button', { name: 'Download the recovery codes' }).click();
  expectNone((await download).suggestedFilename());

  // A page of the app, a reload and "back": gone each time.
  await page.getByRole('link', { name: 'Back to the account' }).click();
  await expect(page.getByText('On, 10 recovery codes left')).toBeVisible();
  expectNone(await traces(page));
  await page.goBack();
  await expect(page.getByRole('heading', { name: 'The second factor is on' })).toBeVisible();
  expectNone(await traces(page));
  await page.reload();
  await expect(page.getByRole('heading', { name: 'The second factor is on' })).toBeVisible();
  expectNone(await traces(page));

  // Nobody was sent them: they only ever came from the server.
  expectNone(sent(net.requests));
  expectNone(JSON.stringify(server().requests()));
  expectNone(messages.join('\n'));
  expect(api.writes()).toEqual([
    'POST /account/totp',
    'POST /account/totp',
    'POST /account/totp/confirm',
  ]);
});

test('the password of the mail server is only in the write that stores it', async ({
  page,
  api,
  net,
}) => {
  api.signedIn = true;
  api.fresh = true;
  api.role = 'admin';
  api.write('smtp', SMTP);
  const messages: string[] = [];
  page.on('console', (message) => messages.push(message.text()));
  await page.goto('/');
  await waitForServiceWorker(page);
  await page.goto('/admin/mail');
  const choice = page.getByRole('radio', { name: /^Enter a password/ });
  const typed = page.getByLabel('New password');
  const clean = async (): Promise<void> => {
    expect(await traces(page)).not.toContain(SMTP_PASSWORD);
  };
  await choice.check();
  await typed.fill(SMTP_PASSWORD);
  // The search finds it in the field, and the document around the field does not have it.
  expect(await traces(page)).toContain(SMTP_PASSWORD);
  expect(await page.content()).not.toContain(SMTP_PASSWORD);

  // Another choice, leaving the page and "back" forget it.
  await page.getByRole('radio', { name: /^Keep the stored password/ }).check();
  await clean();
  await choice.check();
  await typed.fill(SMTP_PASSWORD);
  await page.getByRole('link', { name: 'Back to the admin area' }).click();
  await expect(page.getByRole('link', { name: 'Mail server' })).toBeVisible();
  await clean();
  await page.goBack();
  await expect(choice).toBeVisible();
  await clean();

  await choice.check();
  await typed.fill(SMTP_PASSWORD);
  await page.getByRole('button', { name: 'Preview' }).click();
  await expect(page.getByRole('table')).toContainText('A new password');
  expect(await page.content()).not.toContain(SMTP_PASSWORD);
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved.')).toBeVisible();
  await clean();
  await page.reload();
  await expect(choice).toBeVisible();
  await clean();

  const carriers = net.requests.filter((request) => sent([request]).includes(SMTP_PASSWORD));
  expect(carriers.every(({ url }) => !url.includes(SMTP_PASSWORD))).toBe(true);
  expect(carriers.map(({ method, url }) => `${method} ${new URL(url).pathname}`)).toEqual([
    'PUT /api/v1/settings/smtp',
    'PUT /api/v1/settings/smtp',
  ]);
  expect(messages.join('\n')).not.toContain(SMTP_PASSWORD);
  expect(JSON.stringify(server().requests())).not.toContain(SMTP_PASSWORD);
});

test('the recovery codes of a first passkey, and what its ceremony used, leave with the page', async ({
  page,
  api,
  net,
}) => {
  api.signedIn = true;
  api.fresh = true;
  const messages: string[] = [];
  page.on('console', (message) => messages.push(message.text()));
  await stubPasskeys(page);
  await page.goto('/');
  await waitForServiceWorker(page);
  await page.goto('/account/passkeys');
  await page.getByRole('button', { name: 'Add a passkey' }).click();
  await page.getByRole('textbox', { name: 'Name' }).fill('Laptop');
  await page.getByRole('button', { name: 'Create the passkey' }).click();
  await expect(page.getByRole('heading', { name: 'Save your recovery codes' })).toBeFocused();
  // The search finds the codes where they are meant to be, and nowhere else.
  expect(await traces(page)).toContain(RECOVERY_CODES[0]);
  const nowhere = (text: string): void => {
    expectNone(text);
    // The ceremony, its challenge and the id of the passkey are never on the page.
    for (const used of ['ceremony-1', 'Y2hhbGxlbmdl', STUB_CREDENTIAL]) {
      expect(text).not.toContain(used);
    }
  };
  nowhere(await traces(page, false));

  await page.goBack();
  await expect(
    page.getByRole('heading', { level: 1, name: 'Your stuff, in your cloud.' }),
  ).toBeVisible();
  nowhere(await traces(page));
  await page.goForward();
  await expect(page.getByRole('heading', { name: 'Your passkeys' })).toBeVisible();
  nowhere(await traces(page));

  // The answer of the device went into the body of one request; the codes went nowhere.
  expectNone(JSON.stringify(net.requests));
  expectNone(JSON.stringify(server().requests()));
  nowhere(messages.join('\n'));
  for (const request of net.requests) {
    expect(request.url).not.toContain(STUB_CREDENTIAL);
    expect(JSON.stringify(request.headers)).not.toContain(STUB_CREDENTIAL);
  }
  expect(api.writes()).toEqual(['POST /account/passkeys/options', 'POST /account/passkeys']);
});

interface Shown {
  readonly name: string;
  readonly path: string;
  readonly secret: string;
  /** From the opened page to the secret on it. */
  readonly make: (page: Page) => Promise<void>;
  readonly write: string;
}

const press = (page: Page, name: string): Promise<void> =>
  page.getByRole('button', { name, exact: true }).click();

const SHOWN_ONCE: readonly Shown[] = [
  {
    name: 'the edit link of a text',
    path: '/account/texts',
    secret: EDIT_SECRET,
    make: (page) => press(page, 'Make a link for garden.example.org'),
    write: 'POST /sites/example.org/garden/text/edit-link',
  },
  {
    name: 'the link of a new invitation',
    path: '/admin/invitations',
    secret: INVITATION,
    make: (page) => press(page, 'Create the invitation'),
    write: 'POST /admin/invitations',
  },
  {
    name: 'a new reset link',
    path: '/admin/reset-link',
    secret: RESET_LINK,
    make: async (page) => {
      await page.getByRole('textbox', { name: 'Login name of the account' }).fill('bob');
      await press(page, 'Create the link');
    },
    write: 'POST /admin/users/bob/password-reset',
  },
  {
    name: 'the secret of a new API token',
    path: '/admin/service-accounts',
    secret: API_SECRET,
    make: async (page) => {
      await press(page, 'Tokens of backup-bot');
      await page.getByRole('textbox', { name: 'Name' }).fill('hourly');
      await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
      await press(page, 'Create the token');
    },
    write: 'PUT /admin/users/backup-bot/tokens/hourly',
  },
  {
    name: 'the new secret of an API token',
    path: '/admin/service-accounts',
    secret: NEXT_API_SECRET,
    make: async (page) => {
      await press(page, 'Tokens of backup-bot');
      await press(page, 'New secret for nightly');
      await press(page, 'New secret');
    },
    write: 'POST /admin/users/backup-bot/tokens/nightly/rotate',
  },
  {
    name: 'the secret of a new token of the own account',
    path: '/account/tokens',
    secret: API_SECRET,
    make: async (page) => {
      await page.getByRole('textbox', { name: 'Name' }).fill('hourly');
      await page.getByRole('combobox', { name: 'Sites' }).selectOption({ label: 'Read' });
      await press(page, 'Create the token');
    },
    write: 'PUT /tokens/hourly',
  },
  {
    name: 'the new secret of a token of the own account',
    path: '/account/tokens',
    secret: NEXT_API_SECRET,
    make: async (page) => {
      await press(page, 'New secret for desk');
      await press(page, 'New secret');
    },
    write: 'POST /tokens/desk/rotate',
  },
];

for (const { name, path, secret, make, write } of SHOWN_ONCE) {
  test(`${name} is on the page once and leaves with it`, async ({ page, api, net }) => {
    api.signedIn = true;
    api.fresh = true;
    api.role = 'admin';
    api.services.set('backup-bot', { role: 'user', version: 1 });
    const known = [
      { owner: 'backup-bot', name: 'nightly', scopes: ['sites:read'], expires: null },
      { owner: ALICE.login, name: 'desk', scopes: ['sites:read'], expires: null },
    ];
    const start = (): void => {
      api.tokens = known;
      api.texts.list = [
        { address: 'garden.example.org', title: '', files: [{ name: 'a.md', content: '' }] },
      ];
    };
    start();
    const messages: string[] = [];
    page.on('console', (message) => messages.push(message.text()));
    await page.goto('/');
    await waitForServiceWorker(page);
    const shown = page.locator('main code').filter({ hasText: secret });
    const clean = async (): Promise<void> => {
      await expect(shown).toHaveCount(0);
      expect(await traces(page)).not.toContain(secret);
    };

    // "Done" takes it away.
    await page.goto(path);
    await make(page);
    await expect(shown).toBeVisible();
    // The search finds it where it is meant to be, and nowhere else.
    expect(await traces(page)).toContain(secret);
    expect(await traces(page, false)).not.toContain(secret);
    await press(page, 'Done');
    await clean();

    // So do another page, "back" and a reload.
    start();
    await page.reload();
    await make(page);
    await expect(shown).toBeVisible();
    const own = path.startsWith('/account/');
    await page
      .getByRole('link', { name: own ? 'Back to the account' : 'Back to the admin area' })
      .click();
    await expect(
      page.getByRole('link', { name: own ? 'Manage passkeys' : 'Reserved names' }),
    ).toBeVisible();
    await clean();
    await page.goBack();
    await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
    await clean();
    await page.reload();
    await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
    await clean();

    // Nobody was sent it: it only ever came from the server.
    expect(sent(net.requests)).not.toContain(secret);
    expect(JSON.stringify(server().requests())).not.toContain(secret);
    expect(messages.join('\n')).not.toContain(secret);
    expect(api.writes().filter((one) => one === write).length).toBeGreaterThanOrEqual(2);
    expect(api.unknown).toEqual([]);
  });
}
