import { test as base, expect, type Page, type TestInfo } from '@playwright/test';
import { AccountApi } from './account-api.ts';
import { createA11yGate, type A11yGate } from './a11y.ts';
import { createAxeRunner } from './axe.ts';
import { APPEARANCE_SETTING, NetworkRecorder, TOOLS_SETTING, type ServerLog } from './network.ts';

interface Options {
  /**
   * The privacy rules (own origin only, `GET` of own assets only, no file content) apply to every
   * test and fail it at the end. Only the tests that leak on purpose switch this off.
   */
  enforcePrivacy: boolean;
  /**
   * What `GET /api/v1/settings/appearance` answers (the season layer, SPEC 12): `off` by default, so
   * no spec depends on the date it runs on; a season spec sets a fixed set. `never-written` answers
   * `404` (the server's answer before an admin wrote the group).
   */
  season: string;
  /**
   * The tools `GET /api/v1/settings/tools` says are switched off (ADR 0038). `never-written` (the
   * default) answers `404`, as the server does before an admin wrote the group.
   */
  switchedOff: readonly string[] | 'never-written';
  /**
   * What the server the test runs against received (`BuildCopy.requests`), when the test has its own
   * (`serveBuildCopy`, `specs/offline.spec.ts`): the privacy rules then apply to everything that
   * reached it as well, which is how a service worker's requests are checked in Firefox, where
   * Playwright does not report them. Undefined for the shared preview server, which keeps no log.
   */
  serverLog: ServerLog | undefined;
}

interface Fixtures {
  /** Answers the season setting for every page of the test (`season`). */
  appearance: undefined;
  /** Answers the tool switches for every page of the test (`switchedOff`). */
  toolSwitches: undefined;
  /** Every request of the test, with the privacy rules. */
  net: NetworkRecorder;
  /** Uncaught errors of the page; a test fails when there are any. */
  pageErrors: string[];
  /**
   * What the Content-Security-Policy of the app (docs/security/hosting.md, section 6.5) refused to a page. A test
   * fails when there is anything it did not take out of the list: a tool that breaks a rule would otherwise
   * only look different. Violations inside a worker are not reported to the page.
   */
  refused: string[];
  a11y: A11yGate;
  /**
   * The mocked API for a spec of the account pages (`account-api.ts`). A test that asks for it may see
   * those pages call `/api/v1/…`; every other page keeps the strict rule. An operation the mock does
   * not know fails the test.
   */
  api: AccountApi;
}

/** The app origin, as in `baseURL` of the config. */
function originOf(baseURL: string | undefined): string {
  if (baseURL === undefined) {
    throw new Error('the Playwright config must set `use.baseURL`');
  }
  return new URL(baseURL).origin;
}

export const test = base.extend<Fixtures & Options>({
  enforcePrivacy: [true, { option: true }],
  season: ['off', { option: true }],
  switchedOff: ['never-written', { option: true }],
  serverLog: [undefined, { option: true }],

  // The preview server has no API behind it; this stands in for the app's answer.
  appearance: [
    async ({ context, baseURL, season }, use) => {
      await context.route(`${originOf(baseURL)}${APPEARANCE_SETTING}`, (route) =>
        season === 'never-written'
          ? route.fulfill({
              status: 404,
              contentType: 'application/problem+json',
              body: JSON.stringify({ status: 404, title: 'Not Found' }),
            })
          : route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: JSON.stringify({ season, meta: { etag: '"e2e"' } }),
            }),
      );
      await use(undefined);
    },
    { auto: true },
  ],

  toolSwitches: [
    async ({ context, baseURL, switchedOff }, use) => {
      await context.route(`${originOf(baseURL)}${TOOLS_SETTING}`, (route) =>
        switchedOff === 'never-written'
          ? route.fulfill({
              status: 404,
              contentType: 'application/problem+json',
              body: JSON.stringify({ status: 404, title: 'Not Found' }),
            })
          : route.fulfill({
              status: 200,
              contentType: 'application/json',
              body: JSON.stringify({ disabled: switchedOff, meta: { etag: '"e2e"' } }),
            }),
      );
      await use(undefined);
    },
    { auto: true },
  ],

  net: [
    async ({ context, baseURL, enforcePrivacy, serverLog }, use) => {
      const recorder = new NetworkRecorder(context, originOf(baseURL), undefined, serverLog);
      await use(recorder);
      recorder.dispose();
      if (enforcePrivacy) {
        recorder.assertClean();
      }
    },
    { auto: true },
  ],

  api: async ({ context, baseURL, net }, use) => {
    net.allowAccountApi();
    const api = new AccountApi(originOf(baseURL));
    await api.install(context);
    await use(api);
    expect(api.unknown, 'calls the mocked API does not know').toEqual([]);
  },

  pageErrors: [
    async ({ context }, use) => {
      const errors: string[] = [];
      const listen = (page: Page): void => {
        page.on('pageerror', (error) => {
          errors.push(error.message);
        });
      };
      context.on('page', listen);
      await use(errors);
      context.off('page', listen);
      expect(errors, 'uncaught errors in the page').toEqual([]);
    },
    { auto: true },
  ],

  refused: [
    async ({ context }, use) => {
      const refused: string[] = [];
      await context.exposeBinding('__cspRefused', (_source, text: string) => {
        refused.push(text);
      });
      await context.addInitScript(() => {
        document.addEventListener('securitypolicyviolation', (event) => {
          // An inline style or script of the page names its element. One in a document that is not on screen
          // names none: axe parses a stylesheet in such a document when it is still loading.
          if (event.blockedURI === 'inline' && event.target === document) {
            return;
          }
          const report = (globalThis as { __cspRefused?: (text: string) => void }).__cspRefused;
          report?.(`${event.effectiveDirective} ${event.blockedURI}`);
        });
      });
      await use(refused);
      expect(refused, 'refused by the Content-Security-Policy').toEqual([]);
    },
    { auto: true },
  ],

  // The accessibility gate: axe scans every state a spec puts on screen (T-05, #13).
  // eslint-disable-next-line no-empty-pattern
  a11y: async ({}, use) => {
    await use(createA11yGate(createAxeRunner()));
  },
});

export { expect };

/** Attaches a screenshot of the page to the test report (a smoke artifact, never compared). */
export async function attachScreenshot(
  page: Page,
  testInfo: TestInfo,
  name: string,
): Promise<void> {
  await testInfo.attach(name, {
    body: await page.screenshot({ animations: 'disabled', fullPage: true }),
    contentType: 'image/png',
  });
}
