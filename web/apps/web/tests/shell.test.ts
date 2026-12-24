import {
  getSeason,
  resetSeason,
  setSeasonDecorations,
  setStrings,
  setThemeTexts,
  sharedAnnouncer,
} from '@mozra-the-great/kern';
import { cleanup, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Router, type RouteDefinition } from '../src/app/router/router.svelte.ts';
import Shell from '../src/app/Shell.svelte';
import { loadSeasonLayer, type SeasonLayer } from '../src/app/season.ts';
import type { ToolEntry } from '../src/app/tools.ts';
import { i18n } from '../src/i18n/index.ts';
import { TOOLS, createRouter, makeTool, settle, must, shown } from './app-helpers.ts';

function renderShell(path = '/', tools: readonly ToolEntry[] = TOOLS): Router {
  window.history.replaceState(null, '', path);
  const router = createRouter(tools);
  render(Shell, { router, tools: shown(tools) });
  return router;
}

async function heading(name: string): Promise<HTMLElement> {
  return screen.findByRole('heading', { level: 1, name });
}

beforeEach(() => {
  i18n.setLocale('en');
  document.title = '';
});

afterEach(() => {
  window.history.replaceState(null, '', '/');
  window.localStorage.clear();
  vi.restoreAllMocks();
});

// #493: an address of a stranger must not pass for the end of a trip that was given up.
describe('the way to the sign-in provider', () => {
  const kept = (): string | null => window.sessionStorage.getItem('stuffcloud.provider-trip');
  const show = (persisted: boolean): void => {
    window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted }));
  };

  beforeEach(() => {
    window.sessionStorage.setItem('stuffcloud.provider-trip', 'link /account/provider');
  });

  afterEach(() => {
    window.sessionStorage.clear();
  });

  it.each(['/', '/login', '/nowhere'])('is over when a page of the app is loaded: %s', (path) => {
    renderShell(path);
    expect(kept()).toBe('over');
  });

  it.each(['/login/oidc', '/login/oidc/'])('is kept for the way back: %s', (path) => {
    window.history.replaceState(null, '', path);
    // Not `renderShell`: the page itself would take the trip.
    const notFound: RouteDefinition = {
      id: 'none',
      path: '*',
      load: () => new Promise(() => undefined),
    };
    render(Shell, { router: new Router({ routes: [], notFound }), tools: shown(TOOLS) });
    show(true);
    expect(kept()).toBe('link /account/provider');
  });

  it('is over when the page comes back out of the back/forward cache, not when it first shows', async () => {
    renderShell('/login');
    // Now the visitor leaves for the provider.
    window.sessionStorage.setItem('stuffcloud.provider-trip', 'sign-in /account');
    show(false);
    expect(kept()).toBe('sign-in /account');
    show(true);
    expect(kept()).toBe('over');
    await settle();
  });

  it('is over when the visitor goes on to another page instead', async () => {
    const router = renderShell('/login');
    window.sessionStorage.setItem('stuffcloud.provider-trip', 'sign-in /account');
    router.navigate('/tools');
    await heading('Tools');
    expect(kept()).toBe('over');
  });
});

describe('layout', () => {
  it('has the landmarks: skip link, banner, navigation, main, footer', async () => {
    renderShell();
    await heading('Your stuff, in your cloud.');

    expect(screen.getByRole('link', { name: 'Skip to content' })).toBeTruthy();
    expect(screen.getByRole('banner')).toBeTruthy();
    expect(
      within(screen.getByRole('banner')).getAllByRole('navigation', { name: 'Main' }).length,
    ).toBeGreaterThan(0);
    expect(screen.getByRole('main').id).toBe('main');
    const footer = screen.getByRole('contentinfo');
    expect(within(footer).getByText(/GPL-3\.0 · no trackers/)).toBeTruthy();
    expect(within(footer).getByRole('link', { name: 'Source' }).getAttribute('href')).toMatch(
      /^https:\/\/github\.com\//,
    );
  });

  it('links to the pages about the server from the footer of every page (A-12)', async () => {
    for (const [path, name] of [
      ['/', 'Your stuff, in your cloud.'],
      ['/tools', 'Tools'],
      ['/nowhere', 'Nothing here'],
    ] as const) {
      renderShell(path);
      await heading(name);
      const links = within(must(screen.getAllByRole('contentinfo').at(-1))).getAllByRole('link');
      expect(links.map((link) => link.getAttribute('href')).slice(0, 2)).toEqual([
        '/privacy',
        '/imprint',
      ]);
      cleanup();
    }
  });

  it('makes the skip link the first tab stop and moves focus to main without touching the URL', async () => {
    const user = userEvent.setup();
    renderShell();
    await heading('Your stuff, in your cloud.');

    await user.tab();
    const skip = screen.getByRole('link', { name: 'Skip to content' });
    expect(document.activeElement).toBe(skip);
    await user.keyboard('{Enter}');

    expect(document.activeElement).toBe(screen.getByRole('main'));
    expect(window.location.hash).toBe('');
  });

  it('shows the shell on a deep link without moving focus on first load', async () => {
    renderShell('/tools/merge-pdf');
    await heading('Tool merge-pdf');
    expect(document.activeElement).toBe(document.body);
    expect(document.title).toBe('Tool merge-pdf · stuffcloud');
  });

  it('marks the tools link as the current page on the tools pages only', async () => {
    renderShell('/tools');
    await heading('Tools');
    const link = within(must(screen.getAllByRole('navigation', { name: 'Main' })[0])).getByRole(
      'link',
      { name: 'Tools' },
    );
    expect(link.getAttribute('aria-current')).toBe('page');
  });

  it('does not mark it on the home page', async () => {
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    const link = within(must(screen.getAllByRole('navigation', { name: 'Main' })[0])).getByRole(
      'link',
      { name: 'Tools' },
    );
    expect(link.getAttribute('aria-current')).toBeNull();
  });
});

describe('routing and focus', () => {
  it('navigates by link without a reload, then moves focus to the heading and announces it', async () => {
    const user = userEvent.setup();
    const scroll = vi.spyOn(window, 'scrollTo');
    renderShell();
    await heading('Your stuff, in your cloud.');

    await user.click(screen.getByRole('link', { name: 'Open the tools' }));
    const next = await heading('Tools');
    await settle();

    expect(window.location.pathname).toBe('/tools');
    expect(document.activeElement).toBe(next);
    expect(document.title).toBe('Tools · stuffcloud');
    expect(
      screen.getAllByRole('status').some((node) => node.textContent === 'Navigated to Tools'),
    ).toBe(true);
    expect(scroll).toHaveBeenCalledWith(0, 0);
  });

  it('opens a tool lazily and shows its page', async () => {
    const user = userEvent.setup();
    const load = vi.fn(() => import('./ToolPage.svelte'));
    renderShell('/tools', [makeTool('merge-pdf', 'pdf', 'Merge PDFs', 'PDFs zusammenfügen', load)]);
    await heading('Tools');
    expect(load).not.toHaveBeenCalled();

    await user.click(screen.getByRole('link', { name: /Merge PDFs/ }));

    await heading('Tool merge-pdf');
    expect(load).toHaveBeenCalledTimes(1);
    expect(window.location.pathname).toBe('/tools/merge-pdf');
  });

  it('follows the browser back button and moves focus there as well', async () => {
    const user = userEvent.setup();
    renderShell();
    await heading('Your stuff, in your cloud.');
    await user.click(screen.getByRole('link', { name: 'Open the tools' }));
    await heading('Tools');

    window.history.replaceState(null, '', '/');
    window.dispatchEvent(new PopStateEvent('popstate'));

    const home = await heading('Your stuff, in your cloud.');
    await settle();
    expect(document.activeElement).toBe(home);
  });

  it('shows the 404 page with the ghost for an unknown path', async () => {
    renderShell('/no/such/page');
    const title = await heading('Nothing here');
    expect(title).toBeTruthy();
    expect(document.title).toBe('Nothing here · stuffcloud');
    expect(document.querySelector('[data-mascot="boo"]')).not.toBeNull();
    expect(screen.getByRole('link', { name: 'Go to stuffcloud' }).getAttribute('href')).toBe('/');
  });

  it('shows the 404 page for an unknown tool id and for a malformed escape', async () => {
    renderShell('/tools/unknown-tool');
    await heading('Nothing here');
    window.history.replaceState(null, '', '/tools/%E0%A4%A');
    window.dispatchEvent(new PopStateEvent('popstate'));
    await settle();
    expect(screen.getByRole('heading', { level: 1, name: 'Nothing here' })).toBeTruthy();
  });

  it('goes home from the 404 page', async () => {
    const user = userEvent.setup();
    renderShell('/missing');
    await heading('Nothing here');
    await user.click(screen.getByRole('link', { name: 'Go to stuffcloud' }));
    await heading('Your stuff, in your cloud.');
  });

  it('does not move focus when only the query changes', async () => {
    const user = userEvent.setup();
    renderShell('/tools');
    await heading('Tools');
    const link = screen.getByRole('link', { name: 'Images' });
    link.focus();

    await user.click(link);
    await settle();

    expect(window.location.search).toBe('?category=image');
    expect(document.activeElement).toBe(link);
  });

  it('falls back to main when a page has no heading', async () => {
    const quiet = makeTool(
      'quiet',
      'text',
      'Quiet',
      'Still',
      () => import('./HeadlessPage.svelte'),
    );
    const user = userEvent.setup();
    renderShell('/', [quiet]);
    await heading('Your stuff, in your cloud.');
    await user.click(screen.getByRole('link', { name: 'Open the tools' }));
    await heading('Tools');
    await user.click(screen.getByRole('link', { name: /Quiet/ }));
    await vi.waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole('main'));
    });

    expect(window.location.pathname).toBe('/tools/quiet');
    expect(document.title).toBe('stuffcloud');
  });
});

describe('tools page', () => {
  it('lists the tools with a count and a link each', async () => {
    renderShell('/tools');
    await heading('Tools');
    expect(screen.getByText('3 tools')).toBeTruthy();
    expect(screen.getByRole('link', { name: /Merge PDFs/ }).getAttribute('href')).toBe(
      '/tools/merge-pdf',
    );
    expect(screen.getAllByRole('link', { name: /PDF|image/ }).length).toBeGreaterThanOrEqual(3);
  });

  it('offers the used categories as navigation and filters by one', async () => {
    renderShell('/tools?category=pdf');
    await heading('Tools');
    const nav = screen.getByRole('navigation', { name: 'Categories' });
    expect(
      within(nav)
        .getAllByRole('link')
        .map((link) => link.textContent.trim()),
    ).toEqual(['All', 'PDF', 'Images']);
    expect(within(nav).getByRole('link', { name: 'PDF' }).getAttribute('aria-current')).toBe(
      'page',
    );
    expect(screen.getByText('2 tools')).toBeTruthy();
    expect(screen.queryByRole('link', { name: /Resize image/ })).toBeNull();
  });

  it('uses the singular form for one tool', async () => {
    renderShell('/tools?category=image');
    await heading('Tools');
    expect(screen.getByText('1 tool')).toBeTruthy();
  });

  it('shows everything for an unknown category', async () => {
    renderShell('/tools?category=nope');
    await heading('Tools');
    expect(screen.getByText('3 tools')).toBeTruthy();
    expect(
      within(screen.getByRole('navigation', { name: 'Categories' }))
        .getByRole('link', { name: 'All' })
        .getAttribute('aria-current'),
    ).toBe('page');
  });

  it('shows the empty state when there are no tools', async () => {
    renderShell('/tools', []);
    await heading('Tools');
    expect(screen.getByText('No tools yet')).toBeTruthy();
    expect(screen.queryByRole('navigation', { name: 'Categories' })).toBeNull();
    expect(document.querySelector('[data-mascot="stuffy"]')).not.toBeNull();
  });
});

describe('language', () => {
  it('switches the whole UI without a reload and keeps the choice', async () => {
    const user = userEvent.setup();
    renderShell('/tools');
    await heading('Tools');
    const group = must(screen.getAllByRole('group', { name: 'Language' })[0]);
    const deutsch = within(group).getByRole('button', { name: 'Deutsch' });
    expect(deutsch.getAttribute('aria-pressed')).toBe('false');
    expect(
      within(group).getByRole('button', { name: 'English' }).getAttribute('aria-pressed'),
    ).toBe('true');

    await user.click(deutsch);
    await settle();

    expect(document.documentElement.lang).toBe('de');
    expect(screen.getByRole('link', { name: 'Zum Inhalt springen' })).toBeTruthy();
    expect(screen.getByText('3 Tools')).toBeTruthy();
    expect(screen.getByText('PDFs zusammenfügen')).toBeTruthy();
    expect(screen.getAllByRole('navigation', { name: 'Hauptnavigation' }).length).toBeGreaterThan(
      0,
    );
    expect(screen.getByRole('contentinfo').textContent).toContain('keine Tracker');
    expect(deutsch.getAttribute('aria-pressed')).toBe('true');
    expect(deutsch.getAttribute('lang')).toBe('de');
    expect(window.localStorage.getItem('stuffcloud.locale')).toBe('de');
    expect(window.location.pathname).toBe('/tools');

    await user.click(within(group).getByRole('button', { name: 'English' }));
    expect(screen.getByText('3 tools')).toBeTruthy();
    expect(document.documentElement.lang).toBe('en');
  });

  it('updates the tab title with the language', async () => {
    renderShell('/missing');
    await heading('Nothing here');
    expect(document.title).toBe('Nothing here · stuffcloud');

    i18n.setLocale('de');
    await settle();

    expect(document.title).toBe('Hier ist nichts · stuffcloud');
  });
});

describe('search', () => {
  it('opens with Ctrl+K, finds tools in either language and opens one with Enter', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');

    await user.keyboard('{Control>}k{/Control}');
    const dialog = document.querySelector('dialog');
    expect(dialog?.hasAttribute('open')).toBe(true);

    const input = within(dialog as HTMLElement).getByRole('searchbox', { name: 'Search' });
    await user.type(input, 'zusammen');
    const results = within(dialog as HTMLElement).getByRole('list', { name: 'Search results' });
    expect(within(results).getAllByRole('link')).toHaveLength(1);
    expect(within(dialog as HTMLElement).getByText('1 tool found')).toBeTruthy();

    await user.keyboard('{Enter}');
    await heading('Tool merge-pdf');
    expect(dialog?.hasAttribute('open')).toBe(false);
    expect(window.location.pathname).toBe('/tools/merge-pdf');
  });

  it('adds no landmark of its own: one banner and one contentinfo while it is open (kern#154)', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    expect(screen.getAllByRole('banner', { hidden: true })).toHaveLength(1);
    expect(screen.getAllByRole('contentinfo', { hidden: true })).toHaveLength(1);

    await user.keyboard('{Control>}k{/Control}');
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(true);
    // The title row and footer of kern's Modal carry role="none", so the dialog adds no second
    // banner or contentinfo next to the shell's own.
    expect(screen.getAllByRole('banner', { hidden: true })).toHaveLength(1);
    expect(screen.getAllByRole('contentinfo', { hidden: true })).toHaveLength(1);
  });

  it('opens from the header button and from Cmd+K', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');

    await user.click(must(screen.getAllByRole('button', { name: /Search tools/ })[0]));
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(true);
    document.querySelector('dialog')?.close();
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(false);

    await user.keyboard('{Meta>}k{/Meta}');
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(true);
  });

  it('ignores a bare K and other combinations', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    await user.keyboard('k');
    await user.keyboard('{Control>}j{/Control}');
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(false);
  });

  it('says so when nothing matches and does nothing on Enter', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    await user.keyboard('{Control>}k{/Control}');
    const dialog = must(document.querySelector('dialog'));

    await user.type(within(dialog).getByRole('searchbox'), 'xyz{Enter}');

    expect(within(dialog).getByText('No tools found')).toBeTruthy();
    expect(within(dialog).queryByRole('list')).toBeNull();
    expect(dialog.hasAttribute('open')).toBe(true);
    expect(window.location.pathname).toBe('/');
  });

  it('opens a result by click, closes, and starts empty next time', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    await user.keyboard('{Control>}k{/Control}');
    const dialog = must(document.querySelector('dialog'));
    await user.type(within(dialog).getByRole('searchbox'), 'pdf');
    expect(within(dialog).getAllByRole('link')).toHaveLength(2);

    await user.click(within(dialog).getByRole('link', { name: /Split PDF/ }));
    await heading('Tool split-pdf');

    expect(dialog.hasAttribute('open')).toBe(false);
    await user.keyboard('{Control>}k{/Control}');
    expect(within(dialog).getByRole<HTMLInputElement>('searchbox').value).toBe('');
  });
});

describe('phone menu (kern Navbar, actions in the menu)', () => {
  /** The menu button, and the panel it controls (its `data-open` says whether it is shown on a phone). */
  function menu(): { button: HTMLElement; panel: HTMLElement } {
    const button = screen.getByRole('button', { name: 'Menu' });
    const panel = must(document.getElementById(must(button.getAttribute('aria-controls'))));
    return { button, panel };
  }

  it('toggles with aria-expanded, closes with Escape and returns focus to its button', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    const { button, panel } = menu();
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(panel.getAttribute('data-open')).toBe('false');
    // The panel holds the links and the actions, once.
    expect(within(panel).getByRole('link', { name: 'Tools' })).toBeTruthy();
    expect(within(panel).getByRole('button', { name: /Search tools/ })).toBeTruthy();
    expect(within(panel).getByRole('button', { name: 'Deutsch' })).toBeTruthy();
    expect(screen.getAllByRole('button', { name: /Search tools/ })).toHaveLength(1);

    await user.click(button);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(panel.getAttribute('data-open')).toBe('true');

    await user.keyboard('{Escape}');
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(panel.getAttribute('data-open')).toBe('false');
    expect(document.activeElement).toBe(button);
  });

  it('ignores Escape while closed', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    screen.getByRole('link', { name: 'Skip to content' }).focus();
    await user.keyboard('{Escape}');
    expect(document.activeElement).toBe(screen.getByRole('link', { name: 'Skip to content' }));
  });

  it('marks the page of the link and closes after a navigation', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    const { button, panel } = menu();
    expect(
      within(panel).getByRole('link', { name: 'Tools' }).getAttribute('aria-current'),
    ).toBeNull();
    await user.click(button);

    await user.click(within(panel).getByRole('link', { name: 'Tools' }));
    await heading('Tools');

    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(within(panel).getByRole('link', { name: 'Tools' }).getAttribute('aria-current')).toBe(
      'page',
    );
  });

  it('closes when the search opens from the menu', async () => {
    const user = userEvent.setup();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    const { button, panel } = menu();
    await user.click(button);

    await user.click(within(panel).getByRole('button', { name: /Search tools/ }));

    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(true);
  });
});

describe('offline', () => {
  it('tells the visitor when the connection is lost and when it is back', async () => {
    sharedAnnouncer().clear();
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    const notice = (): HTMLElement | null => document.querySelector('.k-online-status .notice');
    expect(notice()).toBeNull();

    vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
    window.dispatchEvent(new Event('offline'));
    await settle();
    expect(within(must(notice())).getByText('No connection')).toBeTruthy();
    expect(within(must(notice())).getByText('Tools you already opened keep working.')).toBeTruthy();
    // The shell has a live-region announcer, so that is what says it (once), not the notice itself.
    expect(sharedAnnouncer().polite).toBe('No connection');
    expect(document.querySelector('.k-online-status')?.getAttribute('role')).toBeNull();

    vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(true);
    window.dispatchEvent(new Event('online'));
    await settle();
    expect(notice()).toBeNull();
    expect(sharedAnnouncer().polite).toBe('Connection is back');
  });

  it('shows the notice at once when the page opens without a connection', async () => {
    vi.spyOn(window.navigator, 'onLine', 'get').mockReturnValue(false);
    renderShell('/');
    await heading('Your stuff, in your cloud.');
    expect(document.querySelector('.k-online-status .notice')).not.toBeNull();
  });
});

describe('season layer', () => {
  function renderWithSeason(choice: string): void {
    vi.spyOn(globalThis, 'fetch').mockImplementation(() =>
      Promise.resolve(
        new Response(JSON.stringify({ season: choice }), {
          headers: { 'content-type': 'application/json' },
        }),
      ),
    );
    window.history.replaceState(null, '', '/');
    render(Shell, { router: createRouter(TOOLS), tools: shown(TOOLS), season: loadSeasonLayer });
  }

  afterEach(() => {
    resetSeason();
    setSeasonDecorations(true);
    setStrings();
    setThemeTexts();
  });

  it('shows the set the admin chose: decoration hidden from assistive technology, season button in the header', async () => {
    const themeBefore = document.documentElement.getAttribute('data-theme');
    renderWithSeason('christmas');
    await heading('Your stuff, in your cloud.');
    // kern 0.17.0: the visible text is the set name, the accessible name says what the button is for.
    const button = await within(screen.getByRole('banner')).findByRole('button', {
      name: 'Christmas (season)',
    });
    expect(button.textContent).toContain('Christmas');
    const decor = document.querySelectorAll('.k-season-decor');
    expect(decor.length).toBeGreaterThan(0);
    for (const element of decor) {
      expect(element.getAttribute('aria-hidden')).toBe('true');
    }
    // Dark only (`themeControl={false}`): no light/dark switch or menu, and the page theme stays as it is.
    const banner = screen.getByRole('banner');
    expect(banner.querySelector('.k-theme-toggle')).toBeNull();
    expect(within(banner).queryByRole('combobox')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Dark mode' })).toBeNull();
    expect(document.documentElement.getAttribute('data-theme')).toBe(themeBefore);
  });

  it('names the set in the app’s language', async () => {
    renderWithSeason('christmas');
    await within(screen.getByRole('banner')).findByRole('button', { name: 'Christmas (season)' });
    i18n.setLocale('de');
    expect(
      await within(screen.getByRole('banner')).findByRole('button', {
        name: 'Weihnachten (Saison)',
      }),
    ).toBeTruthy();
  });

  it('shows nothing when the admin switched it off', async () => {
    renderWithSeason('off');
    await heading('Your stuff, in your cloud.');
    await vi.waitFor(() => {
      expect(getSeason().choice).toBe('off');
    });
    expect(document.querySelector('.k-season-decor')).toBeNull();
    expect(screen.queryByRole('button', { name: /Christmas/ })).toBeNull();
  });

  it('starts nothing when the shell is gone before the layer arrives', async () => {
    const started = vi.fn(() => Promise.resolve(undefined));
    let arrive: (layer: SeasonLayer) => void = () => undefined;
    const pending = new Promise<SeasonLayer>((resolve) => {
      arrive = resolve;
    });
    window.history.replaceState(null, '', '/');
    const { unmount } = render(Shell, {
      router: createRouter(TOOLS),
      tools: shown(TOOLS),
      season: () => pending,
    });
    await heading('Your stuff, in your cloud.');
    unmount();
    const real = await loadSeasonLayer();
    arrive({ ...real, startSeason: started });
    await vi.waitFor(() => {
      expect(started).toHaveBeenCalledTimes(1);
    });
    expect(document.querySelector('.k-season-decor')).toBeNull();
  });

  it('keeps the page working when the layer cannot load', async () => {
    window.history.replaceState(null, '', '/');
    render(Shell, {
      router: createRouter(TOOLS),
      tools: shown(TOOLS),
      season: () => Promise.reject(new Error('chunk failed')),
    });
    await heading('Your stuff, in your cloud.');
    expect(document.querySelector('.k-season-decor')).toBeNull();
  });
});
