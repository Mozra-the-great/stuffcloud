import {
  SEASON_ART as KERN_SEASON_ART,
  SEASON_SETS,
  getLang,
  getSeason,
  getStrings,
  getThemeTexts,
  resetSeason,
  seasonArtOf,
  setSeasonDecorations,
  setStrings,
  setThemeTexts,
} from '@mozra-the-great/kern';
import { createStuffcloudClient } from '@stuffcloud/api-client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { KERN_ART_DIR } from '../src/app/kern-art.ts';
import { SEASON_ART, seasonArtSource } from '../src/app/season-art.ts';
import {
  API_CHOICES_ARE_KERNS,
  DEFAULT_SEASON,
  SEASON_DECORATIONS_KEY,
  applyLanguage,
  applySeason,
  readSeasonChoice,
  startSeason,
} from '../src/app/season-layer.ts';
import { loadSeasonLayer } from '../src/app/season.ts';
import { readAppFile } from './helpers.ts';

const ORIGIN = 'http://stuff.example';
const SETTING = `${ORIGIN}/api/v1/settings/appearance`;

/** A fetch that answers every request with `response()` and records the URLs and methods. */
function answering(response: () => Response | Promise<Response>): {
  fetch: typeof fetch;
  requests: { url: string; method: string }[];
} {
  const requests: { url: string; method: string }[] = [];
  const fake = (input: RequestInfo | URL): Promise<Response> => {
    const request = input instanceof Request ? input : new Request(input);
    requests.push({ url: request.url, method: request.method });
    return Promise.resolve(response());
  };
  return { fetch: fake, requests };
}

function json(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': status < 400 ? 'application/json' : 'application/problem+json' },
  });
}

function client(fetchImpl: typeof fetch): ReturnType<typeof createStuffcloudClient> {
  return createStuffcloudClient({ baseUrl: ORIGIN, fetch: fetchImpl });
}

afterEach(() => {
  resetSeason();
  setSeasonDecorations(true);
  setStrings();
  setThemeTexts();
  window.localStorage.clear();
});

describe('readSeasonChoice', () => {
  it('reads the admin’s choice with one GET of the settings group', async () => {
    const { fetch, requests } = answering(() =>
      json({ season: 'halloween', meta: { etag: '"x"' } }),
    );
    await expect(readSeasonChoice(client(fetch))).resolves.toBe('halloween');
    expect(requests).toEqual([{ url: SETTING, method: 'GET' }]);
  });

  it.each(['auto', 'off', ...SEASON_SETS])('takes %s', async (season) => {
    const { fetch } = answering(() => json({ season }));
    await expect(readSeasonChoice(client(fetch))).resolves.toBe(season);
  });

  it.each([
    ['a group never written (404)', (): Response => json({ status: 404 }, 404)],
    ['a value kern does not know', (): Response => json({ season: 'spring' })],
    ['a body without season', (): Response => json({})],
    ['a body that is not an object', (): Response => json(null)],
    [
      'an HTML page (no API behind a static deployment)',
      (): Response =>
        new Response('<!doctype html><title>x</title>', {
          status: 200,
          headers: { 'content-type': 'text/html' },
        }),
    ],
    ['a server error', (): Response => json({ status: 500 }, 500)],
  ])('falls back to auto on %s', async (_case, response) => {
    const { fetch } = answering(response);
    await expect(readSeasonChoice(client(fetch))).resolves.toBe(DEFAULT_SEASON);
    expect(DEFAULT_SEASON).toBe('auto');
  });

  it('falls back to auto when the network fails', async () => {
    const failing = (() => Promise.reject(new TypeError('offline'))) as typeof fetch;
    await expect(readSeasonChoice(client(failing))).resolves.toBe('auto');
  });

  it('knows at compile time that the API’s choices are kern’s', () => {
    expect(API_CHOICES_ARE_KERNS).toBe(true);
  });
});

describe('applySeason', () => {
  it('turns the chosen set on with the app’s art and remembers the visitor’s switch', () => {
    const day = applySeason('christmas', new Date('2026-07-01T12:00:00Z'));
    expect(day?.set).toBe('christmas');
    const state = getSeason();
    expect(state.choice).toBe('christmas');
    expect(state.persist).toBe(SEASON_DECORATIONS_KEY);
    expect(SEASON_DECORATIONS_KEY).toBe('stuffcloud.season-decorations');
    expect(state.base).toBe(SEASON_ART);
    setSeasonDecorations(false);
    expect(window.localStorage.getItem(SEASON_DECORATIONS_KEY)).not.toBeNull();
    expect(getSeason().decorations).toBe(false);
  });

  it('follows the date for auto and shows nothing for off', () => {
    expect(applySeason('auto', new Date('2026-10-31T12:00:00Z'))?.set).toBe('halloween');
    expect(applySeason('auto', new Date('2026-07-15T12:00:00Z'))).toBeUndefined();
    expect(applySeason('off', new Date('2026-10-31T12:00:00Z'))).toBeUndefined();
  });
});

describe('startSeason', () => {
  it('reads the choice from the page’s own origin and applies it', async () => {
    const { fetch, requests } = answering(() => json({ season: 'pride' }));
    const day = await startSeason(ORIGIN, fetch);
    expect(day?.set).toBe('pride');
    expect(requests).toEqual([{ url: SETTING, method: 'GET' }]);
  });

  it('uses the global fetch when none is given', async () => {
    const spy = vi
      .spyOn(globalThis, 'fetch')
      .mockImplementation(() => Promise.resolve(json({ season: 'off' })));
    try {
      await expect(startSeason(ORIGIN)).resolves.toBeUndefined();
      expect(getSeason().choice).toBe('off');
      expect(spy).toHaveBeenCalledTimes(1);
    } finally {
      spy.mockRestore();
    }
  });
});

describe('applyLanguage', () => {
  it('switches kern’s season names, switch label and theme texts with the app', () => {
    applyLanguage('de');
    expect(getStrings().themeToggle.seasons.christmas).toBe('Weihnachten');
    expect(getStrings().themeToggle.decorationsLabel).not.toBe('');
    const german = getThemeTexts().christmas.first;
    applyLanguage('en');
    expect(getStrings().themeToggle.seasons.christmas).toBe('Christmas');
    expect(getThemeTexts().christmas.first).not.toBe(german);
  });

  it.each(['de', 'en'] as const)('names %s as the language of kern’s numbers', (locale) => {
    applyLanguage(locale === 'de' ? 'en' : 'de');
    applyLanguage(locale);
    expect(getLang()).toBe(locale);
  });
});

describe('season art', () => {
  it('has a file for every piece of art of every set', () => {
    const paths = (value: unknown): string[] => {
      if (typeof value === 'string') {
        return /^(seasonal|mascots)\//.test(value) ? [value] : [];
      }
      return typeof value === 'object' && value !== null ? Object.values(value).flatMap(paths) : [];
    };
    const days = [
      ...SEASON_SETS.map((set) => ({ set, candles: 0 })),
      ...[1, 2, 3, 4].map((candles) => ({ set: 'advent' as const, candles })),
    ];
    const resolve = SEASON_ART as (path: string) => string | undefined;
    let pieces = 0;
    for (const day of days) {
      for (const piece of paths(seasonArtOf(day))) {
        pieces += 1;
        expect(resolve(piece), `${day.set}: ${piece}`).toBeTypeOf('string');
      }
    }
    expect(pieces).toBeGreaterThan(SEASON_SETS.length);
    expect(Object.keys(KERN_SEASON_ART)).toEqual([...SEASON_SETS]);
  });

  it('gives undefined for a path without an emitted file', () => {
    const source = seasonArtSource({
      [`${KERN_ART_DIR}/seasonal/deco-snow.svg`]: '/assets/snow.svg',
    });
    expect(typeof source === 'function' && source('seasonal/deco-snow')).toBe('/assets/snow.svg');
    expect(typeof source === 'function' && source('seasonal/missing')).toBeUndefined();
  });

  it('reads the globs from the folder KERN_ART_DIR names', () => {
    const text = readAppFile('src/app/season-art.ts');
    expect(text).toContain(`'${KERN_ART_DIR}/seasonal/*.svg'`);
    expect(text).toContain(`'${KERN_ART_DIR}/mascots/*.svg'`);
  });
});

describe('loadSeasonLayer', () => {
  it('loads the layer module', async () => {
    const layer = await loadSeasonLayer();
    expect(typeof layer.startSeason).toBe('function');
    expect(layer.SeasonDecor).toBeTypeOf('function');
    expect(layer.ThemeToggle).toBeTypeOf('function');
  });
});
