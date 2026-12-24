/**
 * The season layer (SPEC 12, #199): the admin's choice from the settings group `appearance`, applied
 * with kern's `setSeason`, kern's `SeasonDecor` behind and around the page and kern's `ThemeToggle`
 * (its season button) in the header. Loaded lazily after the shell (`season.ts`), so the first page
 * load does not carry it; nothing of it blocks or covers content.
 */
import {
  SeasonDecor,
  ThemeToggle,
  de as kernDe,
  deThemeTexts,
  isSeasonChoice,
  setSeason,
  setStrings,
  setThemeTexts,
  type SeasonChoice,
  type SeasonDay,
} from '@mozra-the-great/kern';
import {
  createStuffcloudClient,
  type StuffcloudClient,
  type components,
} from '@stuffcloud/api-client';
import type { Locale } from '../i18n/index.ts';
import { SEASON_ART } from './season-art.ts';

export { SeasonDecor, ThemeToggle };

/** What the server's OpenAPI document allows for `season`. */
type ApiSeasonChoice = components['schemas']['SeasonChoice'];

/** `true` only when the two unions are the same set of strings. */
type SameUnion<A, B> = [A] extends [B] ? ([B] extends [A] ? true : false) : false;

/**
 * Fails the type check when the server's choices and kern's drift apart (the unit test
 * `season-sets.test.ts` compares the values themselves).
 */
export const API_CHOICES_ARE_KERNS: SameUnion<ApiSeasonChoice, SeasonChoice> = true;

/** What applies when the group was never written or cannot be read: the default of the API. */
export const DEFAULT_SEASON: SeasonChoice = 'auto';

/** `localStorage` key of the visitor's own switch (kern's `setSeasonDecorations`). */
export const SEASON_DECORATIONS_KEY = 'stuffcloud.season-decorations';

/**
 * The admin's choice: `GET /api/v1/settings/appearance`. Never written (404), no API behind the page
 * (a static deployment answers with HTML or an error), offline, or a value this kern does not know:
 * the default `auto`. Never throws.
 */
export async function readSeasonChoice(client: StuffcloudClient): Promise<SeasonChoice> {
  try {
    const { data } = await client.GET('/api/v1/settings/appearance');
    const season: unknown = data?.season;
    return isSeasonChoice(season) ? season : DEFAULT_SEASON;
  } catch {
    return DEFAULT_SEASON;
  }
}

/** Turns the layer on for `choice`; the visitor's switch is remembered in this browser. */
export function applySeason(choice: SeasonChoice, date?: Date): SeasonDay | undefined {
  return setSeason(choice, { base: SEASON_ART, persist: SEASON_DECORATIONS_KEY, date });
}

/**
 * The season button's texts in the app's language: kern's German names, switch label and theme
 * texts for `de`, kern's English defaults for `en`. Only the season button's part of kern's strings
 * is set; the app passes its other kern labels itself. The language is named for both, so that numbers and
 * dates of kern do not follow the browser. A component must not count on it, this layer loads late: a
 * number field gets its `locale` from the page (#474).
 */
export function applyLanguage(locale: Locale): void {
  if (locale === 'de') {
    setStrings({ lang: locale, themeToggle: kernDe.themeToggle });
    setThemeTexts(deThemeTexts);
  } else {
    setStrings({ lang: locale });
    setThemeTexts();
  }
}

/** Reads the admin's choice from the server of this page and applies it. */
export async function startSeason(
  origin: string,
  fetchImpl?: typeof fetch,
): Promise<SeasonDay | undefined> {
  const client = createStuffcloudClient(
    fetchImpl === undefined ? { baseUrl: origin } : { baseUrl: origin, fetch: fetchImpl },
  );
  return applySeason(await readSeasonChoice(client));
}
