import { vi } from 'vitest';

/**
 * Makes `tag` the language of the browser for number formats: `Intl.NumberFormat` without a locale takes
 * it, as in a browser, where a test process takes the language of the machine. A locale that is named
 * counts as always. `vi.unstubAllGlobals()` ends it.
 */
export function stubBrowserLanguage(tag: string): void {
  const NumberFormat = new Proxy(Intl.NumberFormat, {
    construct: (target, [locale, options]: ConstructorParameters<typeof Intl.NumberFormat>) =>
      new target(locale ?? tag, options),
  });
  vi.stubGlobal('Intl', Object.create(Intl, { NumberFormat: { value: NumberFormat } }));
}
