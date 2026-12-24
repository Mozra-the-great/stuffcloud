import { createStuffcloudClient, type components } from '@stuffcloud/api-client';
import { isProblem, isRecord } from '../account/answers.ts';
import type { Locale } from '../i18n/index.ts';
import facts from './facts.json';

/**
 * What the public pages of this server say (A-12, ADR 0044): the operator's own words from the settings
 * group `legal`, and the periods from `GET /features`. Both are read without an account; the pages work
 * without an answer.
 */

export type Legal = components['schemas']['Legal'];
export type Retention = components['schemas']['Retention'];

const FIELDS = ['imprint', 'abuse_email', 'privacy_additions_en', 'privacy_additions_de'] as const;
const PERIODS = ['audit_log_days', 'session_idle_minutes', 'session_max_minutes'] as const;

const NOTHING_GIVEN: Legal = {
  imprint: '',
  abuse_email: '',
  privacy_additions_en: '',
  privacy_additions_de: '',
};

/** The periods of a server nobody changed. */
export const DEFAULT_RETENTION: Retention = facts.retention;

/** The settings group in an answer; `undefined` when it is none. */
export function legalOf(data: unknown): Legal | undefined {
  if (!isRecord(data) || !FIELDS.every((field) => typeof data[field] === 'string')) {
    return undefined;
  }
  return Object.fromEntries(FIELDS.map((field) => [field, data[field]])) as unknown as Legal;
}

function retentionOf(data: unknown): Retention | undefined {
  const periods = isRecord(data) ? data['retention'] : undefined;
  return isRecord(periods) && PERIODS.every((name) => typeof periods[name] === 'number')
    ? (periods as unknown as Retention)
    : undefined;
}

/** What the operator says; `undefined` without a usable answer. Never throws. */
export async function readLegal(
  origin: string,
  fetchImpl: typeof fetch = fetch,
): Promise<Legal | undefined> {
  const answer = await createStuffcloudClient({ baseUrl: origin, fetch: fetchImpl })
    .GET('/api/v1/settings/legal')
    .catch(() => undefined);
  // A group that was never written: nothing is given.
  return isProblem(answer?.error, 'not-found') ? NOTHING_GIVEN : legalOf(answer?.data);
}

/** The periods of this server; `undefined` without a usable answer. Never throws. */
export async function readRetention(
  origin: string,
  fetchImpl: typeof fetch = fetch,
): Promise<Retention | undefined> {
  const answer = await createStuffcloudClient({ baseUrl: origin, fetch: fetchImpl })
    .GET('/api/v1/features')
    .catch(() => undefined);
  return retentionOf(answer?.data);
}

export interface Additions {
  readonly text: string;
  readonly lang: Locale;
}

/** What the operator adds to the privacy page: in the language of the page, else in the other one. */
export function additionsOf(legal: Legal | undefined, locale: Locale): Additions | undefined {
  const texts: Readonly<Record<Locale, string>> = {
    en: legal?.privacy_additions_en ?? '',
    de: legal?.privacy_additions_de ?? '',
  };
  const lang = texts[locale] === '' ? (locale === 'en' ? 'de' : 'en') : locale;
  return texts[lang] === '' ? undefined : { text: texts[lang], lang };
}

/** The address for a mail program: only an address, whatever is in the text. */
export function mailto(address: string): string {
  return `mailto:${address.split('@').map(encodeURIComponent).join('@')}`;
}
