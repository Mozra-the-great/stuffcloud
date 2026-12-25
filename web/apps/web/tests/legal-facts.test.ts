import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { SEASON_DECORATIONS_KEY } from '../src/app/season-layer.ts';
import { SWITCHED_OFF_KEY } from '../src/app/shown-tools.svelte.ts';
import { LOCALE_STORAGE_KEY } from '../src/i18n/i18n.svelte.ts';
import facts from '../src/legal/facts.json';
import { CACHE_PREFIX } from '../src/sw/policy.ts';
import { appRoot } from './helpers.ts';

/**
 * The privacy page names every cookie and everything the app keeps in the browser (A-12, ADR 0044). These
 * tests read the sources: a new cookie, a new key or a new place that stores something fails them until
 * the page names it. `e2e/support/fixtures.ts` checks the same in the running app after every test, and
 * `crates/app/tests/integration/legal.rs` compares the names and numbers with the server.
 */

function sources(dir: string, extensions: readonly string[]): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) {
      return entry.name === 'node_modules' ? [] : sources(path, extensions);
    }
    return extensions.some((extension) => entry.name.endsWith(extension)) ? [path] : [];
  });
}

/** What can keep something in a browser, and kern's option that does. Cookies set by scripts are refused by `scripts/ci/check_cookies.py`. */
const STORES =
  /\b(?:localStorage|sessionStorage|indexedDB|caches\s*\.\s*open|getDirectory|persist\s*:)/g;

function code(path: string): string {
  return readFileSync(path, 'utf8')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/^\s*\/\/.*$/gm, '');
}

describe('the names on the privacy page', () => {
  it('are those the app uses', () => {
    expect(Object.values(facts.storage).toSorted()).toEqual(
      [
        LOCALE_STORAGE_KEY,
        SEASON_DECORATIONS_KEY,
        SWITCHED_OFF_KEY,
        'stuffcloud.provider-trip',
      ].toSorted(),
    );
    expect(facts.cachePrefix).toBe(CACHE_PREFIX);
  });

  it('cover every place of the app that keeps something in the browser', () => {
    const root = join(appRoot, 'src');
    const found = sources(root, ['.ts', '.svelte']).flatMap((path) => {
      const uses = [...code(path).matchAll(STORES)].map(([use]) => use.replaceAll(/\s/g, ''));
      return uses.length === 0 ? [] : [[relative(root, path).replaceAll('\\', '/'), uses]];
    });
    // The way through a provider comes with #450; whichever of the two is merged first, the page names its key.
    const trip = 'account/provider/trip-mark.ts';
    const provider = existsSync(join(root, trip));
    // Something new here needs an entry in `facts.json` and a sentence on the page (both languages).
    expect(Object.fromEntries(found)).toEqual({
      // Read, deleted, and the mark that stays (ADR 0054); the other file writes the same entry.
      ...(provider
        ? {
            [trip]: Array.from({ length: 3 }, () => 'sessionStorage'),
            'account/provider/trip.ts': ['sessionStorage'],
          }
        : {}),
      'app/season-layer.ts': ['persist:'],
      'app/shown-tools.svelte.ts': ['localStorage'],
      'app/tool-switches.ts': ['localStorage'],
      'i18n/i18n.svelte.ts': ['localStorage'],
      'sw/worker.ts': ['caches.open', 'caches.open', 'caches.open'],
    });
    if (provider) {
      expect(code(join(root, trip))).toContain(`'${facts.storage.provider}'`);
    }
  });

  it('cover every cookie of the server', () => {
    const crates = resolve(appRoot, '../../../crates');
    const names = readdirSync(crates)
      .flatMap((crate) => sources(join(crates, crate, 'src'), ['.rs']))
      .flatMap((path) => {
        const [product = ''] = readFileSync(path, 'utf8').split('#[cfg(test)]');
        return [...product.matchAll(/HostCookie::new\(\s*("[^"]*"|\w+)/g)].map(([, name]) => name);
      });
    // `edge` sets this one at the address of a site with a password, never at that of the app, so it is not in `facts.json`: the
    // e2e tests would then accept it from the app. No site can get a password yet; the page names it when one can (ADR 0060, part 2).
    const ofSites = '__Host-stuffcloud-site';
    expect(names.toSorted()).toEqual(
      [...Object.values(facts.cookies), ofSites].map((name) => `"${name}"`).toSorted(),
    );
  });
});
