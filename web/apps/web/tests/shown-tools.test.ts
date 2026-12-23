import { render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Router } from '../src/app/router/router.svelte.ts';
import { buildRoutes } from '../src/app/routes.ts';
import Shell from '../src/app/Shell.svelte';
import { ShownTools, SWITCHED_OFF_KEY } from '../src/app/shown-tools.svelte.ts';
import { follow, readSwitchedOff, switchOff } from '../src/app/tool-switches.ts';
import { i18n } from '../src/i18n/index.ts';
import { fakeServer, json, ORIGIN, problem } from './account-helpers.ts';
import { must, settle, TOOLS } from './app-helpers.ts';

// The tools an admin has switched off (ADR 0038, decision 5).

const SETTING = 'GET /settings/tools';
const ids = (tools: ShownTools): string[] => tools.list.map(({ id }) => id);
const ALL = ['merge-pdf', 'split-pdf', 'resize-image'];

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  vi.restoreAllMocks();
  window.localStorage.clear();
  window.history.replaceState(null, '', '/');
});

describe('the last known answer', () => {
  it('is every tool of the build on the first visit', () => {
    const tools = new ShownTools(TOOLS);
    expect(ids(tools)).toEqual(ALL);
    expect(tools.shows('merge-pdf')).toBe(true);
  });

  it('holds on the next visit; an id the build does not know does no harm', () => {
    switchOff(new ShownTools(TOOLS), ['split-pdf', 'dropped']);
    const tools = new ShownTools(TOOLS);
    expect(ids(tools)).toEqual(['merge-pdf', 'resize-image']);
    expect(tools.shows('split-pdf')).toBe(false);
    expect(tools.every).toBe(TOOLS);
  });

  it.each(['', '{', '{}', 'null', '3', '"x"', '[null, 7]'])(
    'is no answer when the storage holds %j',
    (stored) => {
      window.localStorage.setItem(SWITCHED_OFF_KEY, stored);
      expect(ids(new ShownTools(TOOLS))).toEqual(ALL);
    },
  );

  it('is followed without a storage, only not remembered', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    const tools = new ShownTools(TOOLS);
    expect(ids(tools)).toEqual(ALL);
    switchOff(tools, ['merge-pdf']);
    expect(ids(tools)).toEqual(['split-pdf', 'resize-image']);
  });
});

describe('asking the server', () => {
  it('sends one GET without a query', async () => {
    const server = fakeServer();
    server.on(SETTING, json({ disabled: ['jwt'], meta: { etag: '"1"' } }));
    await expect(readSwitchedOff(ORIGIN, server.fetch)).resolves.toEqual(['jwt']);
    expect(server.seen.map(({ operation, url }) => [operation, url])).toEqual([
      [SETTING, `${ORIGIN}/api/v1/settings/tools`],
    ]);
  });

  it('uses the fetch of the page by default', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(json({ disabled: ['jwt'] }));
    await expect(readSwitchedOff(ORIGIN)).resolves.toEqual(['jwt']);
  });

  it('takes a group that was never written as none', async () => {
    const server = fakeServer();
    server.on(SETTING, problem(404, 'not-found'));
    const tools = new ShownTools(TOOLS);
    switchOff(tools, ['merge-pdf']);
    await follow(tools, ORIGIN, server.fetch);
    expect(ids(tools)).toEqual(ALL);
    expect(window.localStorage.getItem(SWITCHED_OFF_KEY)).toBe('[]');
  });

  it.each([
    ['no connection', 'lost' as const],
    ['an error', problem(500, 'internal')],
    ['the page itself', new Response('<!doctype html>', { status: 200 })],
    ['another document', json({ season: 'off' })],
  ])('keeps the last answer with %s', async (_name, answer) => {
    const server = fakeServer();
    server.on(SETTING, answer);
    const tools = new ShownTools(TOOLS);
    switchOff(tools, ['merge-pdf']);
    await follow(tools, ORIGIN, server.fetch);
    expect(ids(tools)).toEqual(['split-pdf', 'resize-image']);
    expect(window.localStorage.getItem(SWITCHED_OFF_KEY)).toBe('["merge-pdf"]');
  });
});

describe('the app with switched-off tools', () => {
  function app(path: string, off: readonly string[] = []): [ShownTools, Router] {
    window.history.replaceState(null, '', path);
    const tools = new ShownTools(TOOLS);
    switchOff(tools, off);
    const router = new Router(buildRoutes(TOOLS, (id) => tools.shows(id)));
    render(Shell, { router, tools });
    return [tools, router];
  }
  const heading = (name: string): Promise<HTMLElement> =>
    screen.findByRole('heading', { level: 1, name });
  const tiles = (): string[] =>
    within(screen.getByRole('main'))
      .getAllByRole('link')
      .map((link) => must(link.getAttribute('href')))
      .filter((href) => href.startsWith('/tools/'));

  it('changes the list, its categories and the search with a new answer', async () => {
    const user = userEvent.setup();
    const [tools] = app('/tools');
    await heading('Tools');
    expect(tiles()).toEqual(ALL.map((id) => `/tools/${id}`));
    switchOff(tools, ['resize-image']);
    await waitFor(() => {
      expect(tiles()).toEqual(['/tools/merge-pdf', '/tools/split-pdf']);
    });
    expect(screen.queryByRole('link', { name: 'Images' })).toBeNull();
    await user.keyboard('{Control>}k{/Control}');
    await user.type(await screen.findByRole('searchbox'), 'resize');
    await settle();
    expect(screen.queryByRole('link', { name: /Resize image/ })).toBeNull();
  });

  it('keeps an open tool until it is left; then its address is unknown', async () => {
    const [tools, router] = app('/tools/merge-pdf');
    await heading('Tool merge-pdf');
    switchOff(tools, ['merge-pdf']);
    router.retry();
    await settle();
    expect(await heading('Tool merge-pdf')).toBeTruthy();
    // The skip link and every other fragment is no way out of the page.
    window.history.replaceState(null, '', '#main');
    window.dispatchEvent(new PopStateEvent('popstate'));
    await settle();
    expect(await heading('Tool merge-pdf')).toBeTruthy();

    router.navigate('/tools');
    await heading('Tools');
    router.navigate('/tools/merge-pdf');
    await heading('Nothing here');
    expect(router.current.found).toBe(false);
  });

  it('opens a tool that is on again when the answer arrives, with its title and without moving the focus', async () => {
    const [tools, router] = app('/tools/merge-pdf', ['merge-pdf']);
    await heading('Nothing here');
    switchOff(tools, []);
    router.retry();
    await heading('Tool merge-pdf');
    await waitFor(() => {
      expect(document.title).toBe('Tool merge-pdf · stuffcloud');
    });
    expect(document.activeElement).toBe(document.body);
  });
});
