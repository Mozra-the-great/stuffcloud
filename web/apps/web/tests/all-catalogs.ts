import { CATALOGS } from '../src/i18n/i18n.svelte.ts';
import { LOCALES, type Locale } from '../src/i18n/locales.ts';
import type { MessageScope } from '../src/i18n/scope.ts';
import type { Catalog } from '../src/i18n/types.ts';

interface ScopeModule {
  readonly messages: MessageScope<string>;
}

/** Every scope of the tools and of the account pages, by its path under `src/i18n/` (`tools/base64`, `shared/pdf`, `pages/account`). */
export const SCOPES: Readonly<Record<string, MessageScope<string>>> = Object.fromEntries(
  Object.entries(
    import.meta.glob<ScopeModule>('../src/i18n/{tools,shared,pages}/*.ts', { eager: true }),
  ).map(([path, module]) => [
    path.replace(/^.*\/i18n\//, '').replace(/\.ts$/, ''),
    module.messages,
  ]),
);

/**
 * The shell catalogue and the catalogues of every tool in one: the keys are unique across all of
 * them (tests/i18n-catalogs.test.ts), so a test that looks a text up by key needs no scope.
 */
export const ALL_CATALOGS: Readonly<Record<Locale, Catalog>> = Object.fromEntries(
  LOCALES.map((locale) => [
    locale,
    Object.assign(
      {},
      CATALOGS[locale],
      ...Object.values(SCOPES).map((scope) => scope.catalogs[locale]),
    ),
  ]),
) as Record<Locale, Catalog>;
