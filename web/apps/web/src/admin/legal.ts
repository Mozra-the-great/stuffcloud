import { t, type AdminKey } from '../i18n/pages/admin.ts';
import { legalOf, type Legal } from '../legal/legal.ts';
import type { FieldErrors, SettingsGroup } from './groups.ts';

/** The settings group `legal` (A-12, ADR 0044): what the operator says on `/imprint` and `/privacy`. */

export const LEGAL_FIELDS = [
  'imprint',
  'abuse_email',
  'privacy_additions_en',
  'privacy_additions_de',
] as const satisfies readonly (keyof Legal)[];
export type LegalField = (typeof LEGAL_FIELDS)[number];

export const LEGAL_LABELS: Readonly<Record<LegalField, AdminKey>> = {
  imprint: 'admin.legal.imprint',
  abuse_email: 'admin.legal.abuse',
  privacy_additions_en: 'admin.legal.additionsEn',
  privacy_additions_de: 'admin.legal.additionsDe',
};

/** The limits of the server, in characters (code points). */
export const MAX_IMPRINT = 4000;
export const MAX_ADDITIONS = 10_000;

const EMPTY: Legal = {
  imprint: '',
  abuse_email: '',
  privacy_additions_en: '',
  privacy_additions_de: '',
};

const INVALID: Readonly<Record<LegalField, () => string>> = {
  imprint: () => t('admin.legal.textInvalid', { max: MAX_IMPRINT }),
  abuse_email: () => t('admin.legal.abuseInvalid'),
  privacy_additions_en: () => t('admin.legal.textInvalid', { max: MAX_ADDITIONS }),
  privacy_additions_de: () => t('admin.legal.textInvalid', { max: MAX_ADDITIONS }),
};

function each<Result>(value: (field: LegalField) => Result): Record<LegalField, Result> {
  return Object.fromEntries(LEGAL_FIELDS.map((field) => [field, value(field)])) as Record<
    LegalField,
    Result
  >;
}

/** The fields without a text; before the group was ever written, all of them. */
export function missingFields(value: Legal | undefined): readonly LegalField[] {
  return LEGAL_FIELDS.filter((field) => (value ?? EMPTY)[field] === '');
}

function toValue(draft: Legal): Legal {
  return each((field) => draft[field].trim());
}

/** What is plainly wrong; the server knows the rules. */
function check(draft: Legal): FieldErrors {
  const value = toValue(draft);
  const long = (text: string, max: number): boolean => Array.from(text).length > max;
  const wrong: Readonly<Record<LegalField, boolean>> = {
    imprint: long(value.imprint, MAX_IMPRINT),
    abuse_email: value.abuse_email !== '' && !value.abuse_email.includes('@'),
    privacy_additions_en: long(value.privacy_additions_en, MAX_ADDITIONS),
    privacy_additions_de: long(value.privacy_additions_de, MAX_ADDITIONS),
  };
  return Object.fromEntries(Object.entries(INVALID).filter(([name]) => wrong[name as LegalField]));
}

export const legal: SettingsGroup<Legal, Legal> = {
  api: {
    get: (client) => client.GET('/api/v1/settings/legal'),
    put: (client, body, params) => client.PUT('/api/v1/settings/legal', { body, params }),
    remove: (client, params) => client.DELETE('/api/v1/settings/legal', { params }),
    parse: legalOf,
  },
  defaults: EMPTY,
  toDraft: (value) => ({ ...(value ?? EMPTY) }),
  check,
  toValue,
  describe: (value) =>
    LEGAL_FIELDS.map((field) => {
      const text = (value ?? EMPTY)[field];
      return { label: LEGAL_LABELS[field], text: text === '' ? t('admin.legal.notGiven') : text };
    }),
  invalid: INVALID,
};
