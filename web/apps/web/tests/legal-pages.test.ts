import { cleanup, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Imprint from '../src/app/pages/Imprint.svelte';
import Privacy from '../src/app/pages/Privacy.svelte';
import { i18n } from '../src/i18n/index.ts';
import { t as data } from '../src/i18n/pages/data.ts';
import facts from '../src/legal/facts.json';
import { fakeServer, json, later, problem, type FakeServer } from './account-helpers.ts';

const GROUP = 'GET /settings/legal';
const FEATURES = 'GET /features';
const LEGAL = {
  imprint: 'Example Operator\n1 Example Street',
  abuse_email: 'abuse@example.com',
  privacy_additions_en: '',
  privacy_additions_de: 'Der Proxy: <b>7 Tage</b>',
  meta: { etag: '"1"' },
};
const RETENTION = { audit_log_days: 90, session_idle_minutes: 45, session_max_minutes: 1440 };

let server: FakeServer;

const text = (): string =>
  document.querySelector('section')?.textContent.replace(/\s+/g, ' ') ?? '';
const alert = (): string => document.querySelector('[role="alert"]')?.textContent.trim() ?? '';
const names = (): string[] => [...document.querySelectorAll('dt')].map((one) => one.textContent);

beforeEach(() => {
  i18n.setLocale('en');
  server = fakeServer();
  vi.spyOn(globalThis, 'fetch').mockImplementation(server.fetch);
});

afterEach(() => {
  cleanup();
  i18n.setLocale('en');
  vi.restoreAllMocks();
});

describe('the imprint', () => {
  it('shows what the operator wrote as text, and only that', async () => {
    server.on(GROUP, json({ ...LEGAL, imprint: '<img src=x> {name}' }));
    render(Imprint);
    expect(text()).toContain('Loading what the operator says');
    expect(await screen.findByText('<img src=x> {name}')).toBeTruthy();
    expect(document.querySelector('section p img')).toBeNull();
    const link = screen.getByRole('link', { name: 'abuse@example.com' });
    expect(link.getAttribute('href')).toBe('mailto:abuse@example.com');
    expect(screen.getByRole('link', { name: 'Privacy' }).getAttribute('href')).toBe('/privacy');
    expect(alert()).toBe('');
  });

  it('has no heading for what is not given', async () => {
    server.on(GROUP, json({ ...LEGAL, abuse_email: '' }));
    render(Imprint);
    await screen.findByRole('heading', { name: 'Who runs this server' });
    expect(screen.queryByRole('heading', { name: 'Report misuse' })).toBeNull();
    cleanup();
    server.on(GROUP, json({ ...LEGAL, imprint: '' }));
    render(Imprint);
    await screen.findByRole('heading', { name: 'Report misuse' });
    expect(screen.queryByRole('heading', { name: 'Who runs this server' })).toBeNull();
    expect(text()).not.toContain('has published nothing');
  });

  it('says so when nothing is given', async () => {
    server.on(GROUP, problem(404, 'not-found'));
    render(Imprint);
    await screen.findByText('The operator of this server has published nothing here.');
    expect(screen.getAllByRole('heading')).toHaveLength(1);
  });

  it('can ask again without an answer, and goes on at the heading', async () => {
    const user = userEvent.setup();
    server.on(GROUP, 'lost', 'lost', json(LEGAL));
    render(Imprint);
    const again = await screen.findByRole('button', { name: 'Ask again' });
    expect(alert()).toMatch(/^The server does not answer at the moment/);
    await user.click(again);
    await waitFor(() => {
      expect(server.seen).toHaveLength(2);
    });
    expect(document.activeElement?.tagName).not.toBe('H1');
    await user.click(await screen.findByRole('button', { name: 'Ask again' }));
    await screen.findByRole('heading', { name: 'Report misuse' });
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    expect(alert()).toBe('');
  });
});

describe('the privacy page', () => {
  it('names every cookie and every entry, and the periods of this server', async () => {
    server.on(GROUP, problem(404, 'not-found'));
    server.on(FEATURES, json({ retention: RETENTION }));
    render(Privacy);
    await waitFor(() => {
      expect(text()).toContain('An entry is kept for 90 days.');
    });
    expect(text()).toContain('A session lasts at most 24 hours, and without use 45 minutes.');
    expect(text()).toContain('for at most 6 hours after the last one');
    expect(text()).toContain('overwritten after about 10 minutes while the server runs');
    expect(text()).toContain(
      'up to about 70 minutes if another account was deleted shortly before',
    );
    expect(text()).toContain('wait only in the memory of the server, for at most 10 minutes');
    expect(text()).toContain('It lasts at most 10 minutes, and as long again');
    expect(text()).toContain(
      'is held for 90 days after its site was deleted, if the site was first published at least 24 hours before that',
    );
    expect(text()).toContain(
      'stay held until 90 days after their site was deleted, if the site was first published at least 24 hours before that',
    );
    expect(text()).toContain('for at most 1 hour after the last one');
    expect(text()).toContain('delivered or given up, about 22 minutes at most');
    expect(text()).toContain('A hash of the address stays there for 24 hours');
    expect(text()).toContain('forgotten with the account, otherwise after 6 hours');
    expect(text()).toContain(
      'It is set when you have given the right password, and lasts 12 hours at most.',
    );
    expect(names()).toEqual([
      ...Object.values(facts.cookies),
      facts.siteCookie,
      ...Object.values(facts.storage),
      `${facts.cachePrefix}…`,
    ]);
    expect(text()).toContain('It is a template and no legal advice.');
    expect(screen.queryByRole('heading', { name: 'From the operator of this server' })).toBeNull();
    expect(alert()).toBe('');
  });

  it('names the page for a copy and the deletion, and its buttons, as they are called there', async () => {
    server.on(GROUP, json(LEGAL));
    server.on(FEATURES, json({ retention: RETENTION }));
    render(Privacy);
    for (const locale of ['en', 'de'] as const) {
      i18n.setLocale(locale);
      await tick();
      const link = screen.getByRole('link', { name: new RegExp(data('data.title')) });
      expect(link.getAttribute('href')).toBe('/account/data');
      for (const key of ['data.title', 'data.copy.get', 'data.delete.start'] as const) {
        expect(text()).toContain(data(key));
      }
    }
  });

  it('shows the additions as text, in the language they are written in', async () => {
    server.on(GROUP, json(LEGAL));
    server.on(FEATURES, json({ retention: RETENTION }));
    render(Privacy);
    const own = await screen.findByText('Der Proxy: <b>7 Tage</b>');
    expect(own.lang).toBe('de');
    i18n.setLocale('de');
    await tick();
    expect(text()).toContain('Ein Eintrag bleibt für 90 Tage.');
    expect(text()).toContain('höchstens 24 Stunden, ohne Nutzung 45 Minuten');
  });

  it('is there without an answer, says so and can ask again', async () => {
    const user = userEvent.setup();
    server.on(GROUP, json(LEGAL));
    server.on(FEATURES, 'lost', json({ retention: RETENTION }));
    render(Privacy);
    expect(text()).toContain('An entry is kept for 365 days.');
    expect(alert()).toBe('');
    const again = await screen.findByRole('button', { name: 'Ask again' });
    expect(alert()).toContain('The periods below are the defaults of stuffcloud');
    expect(text()).toContain('A session lasts at most 7 days, and without use 8 hours.');
    await user.click(again);
    await waitFor(() => {
      expect(text()).toContain('An entry is kept for 90 days.');
    });
    expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says so as well when only the texts of the operator are missing', async () => {
    const answer = later();
    server.on(GROUP, answer.answer);
    server.on(FEATURES, json({ retention: RETENTION }));
    render(Privacy);
    expect(screen.queryByRole('button')).toBeNull();
    answer.send(problem(503, 'unavailable'));
    await screen.findByRole('button', { name: 'Ask again' });
    expect(alert()).not.toBe('');
  });
});
