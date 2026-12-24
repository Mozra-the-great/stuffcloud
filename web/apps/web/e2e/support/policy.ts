import type { BrowserContext } from '@playwright/test';

/**
 * The exemption from the Content-Security-Policy of the app (docs/security/hosting.md, section 6.5), for a test that
 * leaks on purpose: the policy would stop the leak before the check under test can see it. It takes the
 * policy off the answers for one path; everything else keeps it. A page or a worker runs under the policy of its
 * own answer, so name the one that leaks. The offline worker answers without asking the test, so
 * such a test sets `serviceWorkers: 'block'`.
 */
export async function withoutPolicy(context: BrowserContext, path: RegExp): Promise<void> {
  await context.route(
    (url) => path.test(url.pathname),
    async (route) => {
      const response = await route.fetch();
      const headers = response.headers();
      delete headers['content-security-policy'];
      await route.fulfill({ response, headers });
    },
  );
}
