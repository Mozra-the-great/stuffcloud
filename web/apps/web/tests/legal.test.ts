import { afterEach, describe, expect, it, vi } from 'vitest';
import facts from '../src/legal/facts.json';
import {
  additionsOf,
  DEFAULT_RETENTION,
  legalOf,
  mailto,
  readLegal,
  readRetention,
  type Legal,
} from '../src/legal/legal.ts';
import { days, hours, periodOf } from '../src/legal/period.ts';
import { fakeServer, json, ORIGIN, problem } from './account-helpers.ts';

const LEGAL: Legal = {
  imprint: 'Example Operator',
  abuse_email: 'abuse@example.com',
  privacy_additions_en: 'english',
  privacy_additions_de: 'deutsch',
};
const EMPTY: Legal = {
  imprint: '',
  abuse_email: '',
  privacy_additions_en: '',
  privacy_additions_de: '',
};
const RETENTION = { audit_log_days: 100, session_idle_minutes: 30, session_max_minutes: 60 };
const GROUP = 'GET /settings/legal';
const FEATURES = 'GET /features';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('what the operator says', () => {
  it('is read from the group, without its meta data', async () => {
    const server = fakeServer();
    server.on(GROUP, json({ ...LEGAL, meta: { etag: '"1"' } }));
    expect(await readLegal(ORIGIN, server.fetch)).toEqual(LEGAL);
    expect(server.seen.map(({ url }) => url)).toEqual([`${ORIGIN}/api/v1/settings/legal`]);
  });

  it('is nothing while the group was never written', async () => {
    const server = fakeServer();
    server.on(GROUP, problem(404, 'not-found'));
    expect(await readLegal(ORIGIN, server.fetch)).toEqual(EMPTY);
  });

  it.each([
    ['another problem', (): Response => problem(503, 'unavailable')],
    ['a 404 of something else', (): Response => json({}, 404)],
    ['the page of the app', (): Response => new Response('<!doctype html>', { status: 200 })],
    ['another shape', (): Response => json({ ...LEGAL, imprint: 1 })],
    ['a missing field', (): Response => json({ imprint: 'a' })],
    ['no object', (): Response => json(null)],
  ])('is not known after %s', async (_name, answer) => {
    const server = fakeServer();
    server.on(GROUP, answer());
    expect(await readLegal(ORIGIN, server.fetch)).toBeUndefined();
  });

  it('is not known without an answer', async () => {
    const server = fakeServer();
    server.on(GROUP, 'lost');
    expect(await readLegal(ORIGIN, server.fetch)).toBeUndefined();
  });

  it('is asked for with the fetch of the page', async () => {
    const spy = vi
      .spyOn(globalThis, 'fetch')
      .mockImplementation(() => Promise.resolve(json(LEGAL)));
    expect(await readLegal(ORIGIN)).toEqual(LEGAL);
    expect(spy).toHaveBeenCalledTimes(1);
  });

  it('needs every field as a text', () => {
    expect(legalOf(LEGAL)).toEqual(LEGAL);
    for (const field of Object.keys(LEGAL)) {
      expect(legalOf({ ...LEGAL, [field]: undefined }), field).toBeUndefined();
    }
  });
});

describe('the periods', () => {
  it('are those of the server', async () => {
    const server = fakeServer();
    server.on(FEATURES, json({ mail: false, retention: RETENTION }));
    expect(await readRetention(ORIGIN, server.fetch)).toEqual(RETENTION);
    expect(DEFAULT_RETENTION).toEqual(facts.retention);
  });

  it.each<{ body: unknown }>([
    { body: {} },
    { body: { retention: null } },
    { body: null },
    ...Object.keys(RETENTION).map((name) => ({
      body: { retention: { ...RETENTION, [name]: '1' } },
    })),
  ])('are not known after %j', async ({ body }) => {
    const server = fakeServer();
    server.on(FEATURES, json(body));
    expect(await readRetention(ORIGIN, server.fetch)).toBeUndefined();
  });

  it('are not known without an answer', async () => {
    const server = fakeServer();
    server.on(FEATURES, 'lost');
    expect(await readRetention(ORIGIN, server.fetch)).toBeUndefined();
  });
});

describe('the additions to the privacy page', () => {
  it('come in the language of the page, else in the other one, else not at all', () => {
    expect(additionsOf(LEGAL, 'en')).toEqual({ text: 'english', lang: 'en' });
    expect(additionsOf(LEGAL, 'de')).toEqual({ text: 'deutsch', lang: 'de' });
    expect(additionsOf({ ...LEGAL, privacy_additions_en: '' }, 'en')).toEqual({
      text: 'deutsch',
      lang: 'de',
    });
    expect(additionsOf({ ...LEGAL, privacy_additions_de: '' }, 'de')).toEqual({
      text: 'english',
      lang: 'en',
    });
    for (const locale of ['en', 'de'] as const) {
      expect(additionsOf(EMPTY, locale)).toBeUndefined();
      expect(additionsOf(undefined, locale)).toBeUndefined();
    }
  });
});

describe('the link of the address', () => {
  it('is only ever an address', () => {
    expect(mailto('abuse@example.com')).toBe('mailto:abuse@example.com');
    expect(mailto('a?cc=b@example.com')).toBe('mailto:a%3Fcc%3Db@example.com');
    expect(mailto('a+b@example.com')).toBe('mailto:a%2Bb@example.com');
  });
});

describe('a period', () => {
  it.each([
    [5, 5, 'minute'],
    [59, 59, 'minute'],
    [60, 1, 'hour'],
    [90, 90, 'minute'],
    [480, 8, 'hour'],
    [1440, 24, 'hour'],
    [2160, 36, 'hour'],
    [2880, 2, 'day'],
    [10_080, 7, 'day'],
  ] as const)('of %i minutes is %i %s', (minutes, value, unit) => {
    expect(periodOf(minutes)).toEqual({ value, unit });
  });

  it('can be given in hours and days', () => {
    expect(hours(6)).toEqual({ value: 6, unit: 'hour' });
    expect(hours(48)).toEqual({ value: 2, unit: 'day' });
    expect(days(1)).toEqual({ value: 1, unit: 'day' });
  });
});
