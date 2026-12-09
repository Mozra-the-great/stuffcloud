import { DEFAULT_LOCALE, type Locale } from './locales.ts';
import { i18n } from './i18n.svelte.ts';
import type { MessageKey } from './messages/en.ts';
import { formatMessage } from './translate.ts';
import type { Catalog, Message, MessageParams } from './types.ts';

/**
 * The texts of one tool (or of what several tools share), loaded with the code that uses them.
 *
 * The shell catalogue (`messages/en.ts`, `messages/de.ts`) holds what the shell renders; the texts a
 * tool shows inside its own page are a scope in `tools/<id>.ts` that only the tool's files import,
 * so Rollup puts them into the tool's lazy chunk and a visitor who never opens the tool never
 * downloads them (ADR 0011, addendum). Both languages travel together, so the language switch
 * inside an open tool is as instant as everywhere else: `t` reads the reactive `i18n.locale`.
 */
export interface MessageScope<Key extends string> {
  /** Text for `key` in the current locale: the scope, its bases, then the shell catalogue. */
  readonly t: (key: Key, params?: MessageParams) => string;
  /** The message of this scope or one of its bases (not the shell), or `undefined`. */
  readonly lookup: (locale: Locale, key: string) => Message | undefined;
  /** The scope's own texts, for the catalogue checks. */
  readonly catalogs: Readonly<Record<Locale, Catalog>>;
  readonly bases: readonly MessageScope<never>[];
}

/** The keys a scope accepts in `t`. */
export type ScopeKey<Scope> = Scope extends MessageScope<infer Key> ? Key : never;

/**
 * Declares a scope from its English texts (the source of its keys) and the German ones. `de` must
 * have exactly the keys of `en`: a missing or an extra key does not compile. `bases` are scopes
 * whose texts this one may use as well (the PDF tools use the texts they share); the shell
 * catalogue is always available. Key names are unique across all catalogues (a test checks it).
 */
export function defineMessages<
  const En extends Readonly<Record<string, Message>>,
  const Bases extends readonly MessageScope<never>[] = readonly [],
>(
  en: En,
  de: Readonly<Record<keyof NoInfer<En>, Message>>,
  bases?: Bases,
): MessageScope<Extract<keyof En, string> | ScopeKey<Bases[number]> | MessageKey> {
  const catalogs: Readonly<Record<Locale, Catalog>> = { en, de };
  const used: readonly MessageScope<never>[] = bases ?? [];
  const lookup = (locale: Locale, key: string): Message | undefined => {
    const own = catalogs[locale];
    if (Object.hasOwn(own, key)) {
      return own[key];
    }
    for (const base of used) {
      const found = base.lookup(locale, key);
      if (found !== undefined) {
        return found;
      }
    }
    return undefined;
  };
  return {
    t: (key, params) => {
      const locale = i18n.locale;
      const message = lookup(locale, key) ?? lookup(DEFAULT_LOCALE, key);
      return message === undefined
        ? i18n.translate(key, params)
        : formatMessage(locale, message, params);
    },
    lookup,
    catalogs,
    bases: used,
  };
}
