import type { Locator, Page } from '@playwright/test';
import { ALICE, CHALLENGE, problem } from '../support/account-api.ts';
import { attachScreenshot, expect, test } from '../support/fixtures.ts';
import { expectKeyboardOnly, open } from '../support/keyboard.ts';
import { EDIT_SECRET } from '../support/mock-texts.ts';
import type { NetworkRecorder } from '../support/network.ts';
import { expectNoHorizontalScroll } from '../support/reflow.ts';
import { cachedPaths, cacheNames, waitForServiceWorker } from '../support/service-worker.ts';

// The account pages (#141, ADR 0028): sign-in with the second step, the account, signing out. The API is
// mocked (`support/account-api.ts`, fixture `api`); the mock checks the CSRF token of every write, so a
// page that kept the token of the session before would fail here.

const name = (page: Page): Locator =>
  page.getByRole('textbox', { name: 'Login name or e-mail address' });
const password = (page: Page): Locator => page.getByLabel('Password');
const code = (page: Page): Locator =>
  page.getByRole('textbox', { name: 'Code from your authenticator app' });
const alert = (page: Page): Locator => page.locator('main .k-status-message[role="alert"]');

async function signIn(page: Page): Promise<void> {
  await name(page).fill(ALICE.login);
  await password(page).fill(ALICE.password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
}

async function expectAccount(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { level: 1, name: 'Account' })).toBeFocused();
  await expect(page.getByText(ALICE.login, { exact: true })).toBeVisible();
}

/** Nothing secret is in an address, a header but the one of the CSRF token, a storage or the page. */
async function expectNoTrace(page: Page, net: NetworkRecorder, token: string): Promise<void> {
  const secrets = [ALICE.password, ALICE.code, CHALLENGE, token];
  const left = await page.evaluate(() => ({
    address: window.location.href,
    history: JSON.stringify(window.history.state),
    storage: JSON.stringify([
      Object.entries(window.localStorage),
      Object.entries(window.sessionStorage),
    ]),
    page: document.documentElement.outerHTML,
  }));
  const addresses = net.requests.map((request) => decodeURIComponent(request.url)).join('\n');
  const headers = net.requests
    .map((request) =>
      JSON.stringify(
        Object.entries(request.headers).filter(([header]) => header !== 'x-csrf-token'),
      ),
    )
    .join('\n');
  for (const secret of secrets) {
    for (const [place, text] of Object.entries({ ...left, addresses, headers })) {
      expect(text.includes(secret), `a secret in: ${place}`).toBe(false);
    }
  }
}

test.describe('signing in', () => {
  test('the way from the header to the account, and out again', async ({
    page,
    api,
    a11y,
    net,
  }, testInfo) => {
    const messages: string[] = [];
    page.on('console', (message) => messages.push(message.text()));
    await open(page, '/', 'Your stuff, in your cloud.');
    expect(api.operations()).toEqual([]);
    await page.getByRole('banner').getByRole('link', { name: 'Account' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    await expect(page).toHaveURL('/login?next=%2Faccount');
    await expect(page.getByRole('link', { name: 'Forgot your password?' })).toBeVisible();
    await expect(page.getByRole('link', { name: 'Create an account' })).toHaveCount(0);
    await a11y.check(page, 'login');
    await attachScreenshot(page, testInfo, 'login');

    await signIn(page);
    await expectAccount(page);
    await expect(page.getByText('0 of 100', { exact: true })).toBeVisible();
    await expect(page).toHaveURL('/account');
    await expect(page.getByText(ALICE.email)).toBeVisible();
    await a11y.check(page, 'account');
    await attachScreenshot(page, testInfo, 'account');
    await expectNoTrace(page, net, api.token);
    expect(messages.join('\n')).not.toContain(ALICE.password);

    // The login is not in the history: "back" leads to the page before it.
    await page.goBack();
    await expect(
      page.getByRole('heading', { level: 1, name: 'Your stuff, in your cloud.' }),
    ).toBeFocused();
    await page.goForward();
    await expectAccount(page);

    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    await expect(page).toHaveURL('/login');
    await expect(page.getByText('You are signed out.')).toBeVisible();
    expect(api.signedIn).toBe(false);
    await a11y.check(page, 'login after the sign-out');
  });

  test('with the keyboard alone, second step included', async ({ page, api, a11y }) => {
    api.secondFactor = true;
    await open(page, '/login', 'Sign in');
    await expectKeyboardOnly(page, 'login');
    await name(page).focus();
    await page.keyboard.type(ALICE.login);
    await page.keyboard.press('Tab');
    await expect(password(page)).toBeFocused();
    await page.keyboard.type(ALICE.password);
    await page.keyboard.press('Enter');

    await expect(code(page)).toBeFocused();
    await expect(page.getByRole('form', { name: 'Confirm it is you' })).toBeVisible();
    await a11y.check(page, 'second step');
    await page.keyboard.press('Tab');
    await expect(page.getByRole('button', { name: 'Confirm' })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(page.getByRole('button', { name: 'Use a recovery code' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('textbox', { name: 'Recovery code' })).toBeFocused();
    await a11y.check(page, 'second step, recovery code');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Space');
    await expect(code(page)).toBeFocused();
    await page.keyboard.type('123-456');
    await page.keyboard.press('Enter');
    await expectAccount(page);
  });

  test('a code that is pasted or filled in, and the message about half a code', async ({
    page,
    api,
    a11y,
  }) => {
    api.secondFactor = true;
    await open(page, '/login', 'Sign in');
    // To the clipboard with the keyboard, as somebody copies a code out of a message.
    await name(page).fill('123 456');
    await name(page).press('ControlOrMeta+a');
    await name(page).press('ControlOrMeta+c');
    await signIn(page);
    await expect(code(page)).toBeFocused();
    await expect(code(page)).toHaveAttribute('autocomplete', 'one-time-code');
    await expect(code(page)).toHaveAccessibleDescription('Six digits.');

    await page.keyboard.type('12');
    await page.keyboard.press('Enter');
    await expect(code(page)).toHaveAttribute('aria-invalid', 'true');
    await expect(code(page)).toHaveAccessibleDescription('The code has six digits.');
    await expect(code(page)).toBeFocused();
    await expect(code(page)).toHaveValue('12');

    // A whole code takes the place of what is there; the sixth digit sends nothing by itself.
    await page.keyboard.press('ControlOrMeta+v');
    await expect(code(page)).toHaveValue(ALICE.code);
    await expect(code(page)).toHaveAccessibleDescription('Six digits.');
    await a11y.check(page, 'second step, whole code');
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await expect(code(page)).toHaveValue('');
    // A password manager sets the text at once, separator included.
    await code(page).fill('123-456');
    await expect(code(page)).toHaveValue(ALICE.code);
    expect(api.operations()).not.toContain('POST /auth/login/second-factor');
    await page.keyboard.press('Enter');
    await expectAccount(page);
  });

  test('with a recovery code, and what is left of them', async ({ page, api, a11y, net }) => {
    api.secondFactor = true;
    await open(page, '/login?next=%2Faccount', 'Sign in');
    await signIn(page);
    await page.getByRole('button', { name: 'Use a recovery code' }).click();
    await page.getByRole('textbox', { name: 'Recovery code' }).fill(ALICE.recoveryCode);
    await page.getByRole('button', { name: 'Confirm' }).click();
    await expectAccount(page);
    await expect(page.getByText('You used a recovery code. 7 are left.')).toBeVisible();
    await a11y.check(page, 'account with the notice about recovery codes');
    await expectNoTrace(page, net, api.token);
  });

  test('somebody who is signed in does not see the form again', async ({ page, api }) => {
    api.signedIn = true;
    await page.goto('/login');
    await expectAccount(page);
  });
});

test.describe('an address somebody else wrote', () => {
  // The app never writes such an address (`isAppAddress`), so opening it breaks the rule for pages.
  test.use({ enforcePrivacy: false });

  test('never leads out of the app', async ({ page, api, net }) => {
    for (const next of ['https://other.example/', '//other.example/', '/..//other.example/']) {
      api.signedIn = true;
      await page.goto(`/login?next=${encodeURIComponent(next)}`);
      await expectAccount(page);
      expect(new URL(page.url()).pathname).toBe('/account');
    }
    expect(net.requests.map((request) => new URL(request.url).hostname)).not.toContain(
      'other.example',
    );
  });
});

test.describe('what can go wrong', () => {
  test('missing fields, wrong credentials, a wait and no server', async ({ page, api, a11y }) => {
    await open(page, '/login', 'Sign in');
    // The region is there before it has something to say.
    await expect(alert(page)).toBeAttached();
    await expect(alert(page)).toHaveText('');
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(name(page)).toBeFocused();
    await expect(page.getByText('Enter your password.')).toBeVisible();
    await a11y.check(page, 'login, fields missing');

    await name(page).fill(ALICE.login);
    await password(page).fill('not it');
    await password(page).press('Enter');
    await expect(alert(page)).toHaveText('The login name or the password is wrong.');
    await expect(password(page)).toBeFocused();
    await expect(password(page)).toHaveValue('');
    await a11y.check(page, 'login, wrong credentials');

    api.plan('POST /auth/login', problem(429, 'too-many-requests', '', { 'retry-after': '90' }));
    await signIn(page);
    await expect(alert(page)).toHaveText('Too many attempts. Wait 2 minutes, then try again.');
    await a11y.check(page, 'login, too many attempts');

    api.plan('POST /auth/login', 'lost');
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expect(alert(page)).toHaveText(
      'The server does not answer. Check the connection and try again.',
    );
    await expect(page.getByRole('button', { name: 'Sign in', exact: true })).toBeFocused();
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await expectAccount(page);
  });

  test('a wrong code, a locked app, and starting again', async ({ page, api, a11y }) => {
    api.secondFactor = true;
    await open(page, '/login', 'Sign in');
    await signIn(page);
    await code(page).fill('12');
    await code(page).press('Enter');
    await expect(page.getByText('The code has six digits.')).toBeVisible();
    await a11y.check(page, 'second step, malformed code');
    await code(page).fill('654321');
    await code(page).press('Enter');
    await expect(alert(page)).toContainText('This code does not work.');
    await expect(code(page)).toBeFocused();
    await a11y.check(page, 'second step, wrong code');

    api.plan('POST /auth/login/second-factor', problem(403, 'second-factor-locked'));
    await code(page).fill(ALICE.code);
    await code(page).press('Enter');
    await expect(alert(page)).toContainText('Use a recovery code.');
    await a11y.check(page, 'second step, locked');

    await page.getByRole('button', { name: 'Start again' }).click();
    await expect(name(page)).toBeFocused();
    await expect(password(page)).toHaveValue('');
    await expect(alert(page)).toHaveText('');
  });

  test('an address without an API behind it', async ({ page, api, a11y }) => {
    const html = { status: 200, body: 'a page', headers: {} };
    api.plan('GET /auth/session', html, html, html);
    await page.goto('/account');
    await expect(
      page.getByRole('heading', { level: 1, name: 'Something went wrong' }),
    ).toBeFocused();
    await a11y.check(page, 'account without a server');
    await page.goto('/login');
    await expect(alert(page)).toContainText('The server does not answer.');
    await page.getByRole('link', { name: 'Account' }).click();
    await page.getByRole('button', { name: 'Try again' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
  });
});

test.describe('signing out', () => {
  test.beforeEach(({ api }) => {
    api.signedIn = true;
  });

  test('everywhere, with the keyboard', async ({ page, api, a11y }) => {
    await page.goto('/account');
    await expect(page.getByText(ALICE.login, { exact: true })).toBeVisible();
    await expectKeyboardOnly(page, 'account');
    await page.getByRole('button', { name: 'Sign out everywhere' }).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
    await expect(page.getByText('You are signed out. 3 sessions were ended.')).toBeVisible();
    expect(api.signedIn).toBe(false);
    await a11y.check(page, 'login after signing out everywhere');
  });

  for (const [locale, box, button, said] of [
    [
      'en',
      'When I sign out everywhere, also end the edit links of my texts',
      'Sign out everywhere',
      'You are signed out. 3 sessions were ended. 1 edit link was ended.',
    ],
    [
      'de',
      'Beim Abmelden überall auch die Bearbeitungslinks meiner Texte beenden',
      'Überall abmelden',
      'Du bist abgemeldet. 3 Sitzungen wurden beendet. 1 Bearbeitungslink wurde beendet.',
    ],
  ] as const) {
    test(`everywhere with the edit links, with the keyboard (${locale})`, async ({
      page,
      api,
      a11y,
    }) => {
      api.texts.list = [
        { address: 'garden.example.org', title: '', files: [], secret: EDIT_SECRET },
        { address: 'meadow.example.org', title: '', files: [] },
      ];
      await page.goto('/account');
      if (locale === 'de') {
        await page.getByRole('button', { name: 'Deutsch' }).click();
      }
      const links = page.getByRole('checkbox', { name: box });
      await expect(links).not.toBeChecked();
      await links.focus();
      await page.keyboard.press('Space');
      await expect(links).toBeChecked();
      await a11y.check(page, `account, edit links chosen (${locale})`);
      await page.keyboard.press('Tab');
      await page.keyboard.press('Tab');
      await expect(page.getByRole('button', { name: button })).toBeFocused();
      await page.keyboard.press('Enter');
      await expect(page.getByText(said)).toBeVisible();
      expect(api.texts.list.every(({ secret }) => secret === undefined)).toBe(true);
    });
  }

  for (const [button, operation] of [
    ['Sign out', 'DELETE /auth/session'],
    ['Sign out everywhere', 'DELETE /auth/sessions'],
  ] as const) {
    test(`"${button}" that races another tab is repeated until the session is gone`, async ({
      page,
      api,
    }) => {
      await page.goto('/account');
      await expect(page.getByText(ALICE.login, { exact: true })).toBeVisible();
      const gone = problem(401, 'unauthenticated');
      api.plan(operation, gone, gone);
      await page.getByRole('button', { name: button, exact: true }).click();
      await expect(page.getByRole('heading', { level: 1, name: 'Sign in' })).toBeFocused();
      expect(api.signedIn).toBe(false);
      expect(
        api
          .operations()
          // Without what the page only reads to show it.
          .filter((one) => !/^GET \/(?:account|features)/.test(one))
          .slice(1, 6),
      ).toEqual([operation, 'GET /auth/session', operation, 'GET /auth/session', operation]);
    });
  }

  test('says so when it did not work', async ({ page, api, a11y }) => {
    await page.goto('/account');
    api.plan('DELETE /auth/session', 'lost');
    await page.getByRole('button', { name: 'Sign out', exact: true }).click();
    await expect(alert(page)).toHaveText('The server does not answer. You may still be signed in.');
    await expect(page.getByRole('button', { name: 'Sign out', exact: true })).toBeFocused();
    await a11y.check(page, 'account, sign-out failed');
  });
});

test.describe('layout and language', () => {
  test('fits in 320 pixels and moves nothing with reduced motion', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.secondFactor = true;
    await page.setViewportSize({ width: 320, height: 640 });
    const still = async (): Promise<void> => {
      await expectNoHorizontalScroll(page);
      expect(
        await page.evaluate(
          () => document.getAnimations().filter((one) => one.playState === 'running').length,
        ),
      ).toBe(0);
    };
    await open(page, '/login', 'Sign in');
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await still();
    await a11y.check(page, 'login at 320 px');
    await signIn(page);
    await expect(code(page)).toBeFocused();
    await still();
    await a11y.check(page, 'second step at 320 px');
    await attachScreenshot(page, testInfo, 'second-step-320');
    await code(page).fill(ALICE.code);
    await code(page).press('Enter');
    await expectAccount(page);
    await still();
    await a11y.check(page, 'account at 320 px');
  });

  test('in German', async ({ page, api, a11y }) => {
    api.secondFactor = true;
    await open(page, '/login', 'Sign in');
    await page.getByRole('button', { name: 'Deutsch' }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Anmelden' })).toBeVisible();
    await a11y.check(page, 'login (de)');
    await page.getByRole('textbox', { name: 'Anmeldename oder E-Mail-Adresse' }).fill(ALICE.login);
    await page.getByLabel('Passwort').fill(ALICE.password);
    await page.getByRole('button', { name: 'Anmelden', exact: true }).click();
    await expect(
      page.getByRole('textbox', { name: 'Code aus deiner Authenticator-App' }),
    ).toBeFocused();
    await a11y.check(page, 'second step (de)');
    await page.keyboard.type(ALICE.code);
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { level: 1, name: 'Konto' })).toBeFocused();
    await a11y.check(page, 'account (de)');
  });

  test('the last changes of the sign-in, in both languages and at 320 px', async ({
    page,
    api,
    a11y,
  }, testInfo) => {
    api.signedIn = true;
    api.changes = [
      { kind: 'second_factor_reset', at: '2026-12-23T10:00:00Z' },
      { kind: 'passkey_added', at: '2026-12-22T10:00:00Z' },
      { kind: 'passkey_added', at: '2026-12-21T10:00:00Z' },
      { kind: 'api_token_changed', at: '2026-12-20T10:00:00Z' },
      { kind: 'service_token_changed', at: '2026-12-19T10:00:00Z' },
    ];
    await page.goto('/account');
    const title = page.getByRole('heading', {
      level: 2,
      name: 'Last changes to your sign-in and API tokens',
    });
    await expect(title).toBeVisible();
    await expect(page.getByText('Passkey added')).toBeVisible();
    await expect(page.getByText(/^A token of a service account is none of yours/)).toBeVisible();
    await a11y.check(page, 'account with changes');
    await expectKeyboardOnly(page, 'account with changes');
    await page.setViewportSize({ width: 320, height: 640 });
    await expectNoHorizontalScroll(page);
    // Beside a long name a date would have room for one letter a line.
    const box = await page.locator('.changes dd').first().boundingBox();
    expect(box?.width).toBeGreaterThan(200);
    await a11y.check(page, 'account with changes at 320 px');
    await attachScreenshot(page, testInfo, 'account-changes');
  });
});

test('no answer of the API ends up in the cache of the offline worker', async ({ page, api }) => {
  await open(page, '/login', 'Sign in');
  await waitForServiceWorker(page);
  await signIn(page);
  await expectAccount(page);
  expect(api.operations()).toContain('POST /auth/login');
  for (const cache of await cacheNames(page)) {
    const paths = await cachedPaths(page, cache);
    expect(paths.length).toBeGreaterThan(0);
    expect(paths.every((path) => path === '/' || path.startsWith('/assets/'))).toBe(true);
  }
});
