import { t } from '../i18n/pages/admin.ts';

/** A filter of a list and what it is set to; an empty text is a filter that is not set. */
export type NamedFilter = readonly [name: string, value: string];

/** What a list is filtered by, in words; `undefined` when it is everything. */
export function filtersText(filters: readonly NamedFilter[]): string | undefined {
  const set = filters
    .filter(([, value]) => value !== '')
    .map(([name, value]) => t('admin.filter', { name, value }));
  return set.length === 0 ? undefined : t('admin.filters', { filters: set.join(', ') });
}
