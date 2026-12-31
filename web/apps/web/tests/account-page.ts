/** Opens an account page with a fake server and records where it navigates to. */
import { render, screen } from '@testing-library/svelte';
import userEvent, { type UserEvent } from '@testing-library/user-event';
import { SessionStore } from '../src/account/session.ts';
import type { Router } from '../src/app/router/router.svelte.ts';
import AccountHost from './AccountHost.svelte';
import { fakeServer, ORIGIN, signedOut, type FakeServer } from './account-helpers.ts';
import { must } from './app-helpers.ts';

const READ = 'GET /auth/session';

type Navigation = readonly [to: string, options: { readonly replace?: boolean } | undefined];

export interface Opened {
  readonly server: FakeServer;
  readonly user: UserEvent;
  readonly navigations: Navigation[];
  readonly unmount: () => void;
}

export function open(
  page:
    | 'login'
    | 'provider'
    | 'links'
    | 'account'
    | 'register'
    | 'reset'
    | 'password'
    | 'factor'
    | 'passkeys'
    | 'tokens'
    | 'sessions'
    | 'data'
    | 'upload'
    | 'usage'
    | 'texts'
    | 'edit'
    | 'anonymous'
    | 'admin',
  prepare: (server: FakeServer) => void,
  query = '',
  admin?: string,
): Opened {
  const server = fakeServer();
  server.on(READ, signedOut());
  prepare(server);
  const navigations: Navigation[] = [];
  const router = {
    navigate: (to: string, options?: { readonly replace?: boolean }): void => {
      navigations.push([to, options]);
    },
  } as unknown as Router;
  const { unmount } = render(AccountHost, {
    page,
    session: new SessionStore(ORIGIN, { fetch: server.fetch }),
    router,
    query,
    admin,
  });
  return { server, user: userEvent.setup(), navigations, unmount };
}

export const press = (user: UserEvent, name: string): Promise<void> =>
  user.click(screen.getByRole('button', { name }));

/** The one alert region of the page (not the alerts of the fields or the toasts). */
export function alertText(): string {
  return must(document.querySelector('main .k-status-message[role="alert"]')).textContent.trim();
}
