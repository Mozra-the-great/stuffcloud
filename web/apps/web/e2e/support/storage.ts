import type { BrowserContext } from '@playwright/test';

/** The names of what the pages of one origin have left in the browser. */
export interface StoredNames {
  readonly cookies: readonly string[];
  /** The keys of `localStorage` and `sessionStorage`. */
  readonly storage: readonly string[];
  readonly caches: readonly string[];
  /** The databases of IndexedDB. */
  readonly databases: readonly string[];
}

/** The names on the privacy page (`src/legal/facts.json`). */
export interface KnownNames {
  readonly cookies: Readonly<Record<string, string>>;
  readonly storage: Readonly<Record<string, string>>;
  readonly cachePrefix: string;
}

/** Reads the names from the pages of `context` that are still open on `origin`. */
export async function storedNames(context: BrowserContext, origin: string): Promise<StoredNames> {
  const cookies = await context.cookies(origin);
  const found = {
    cookies: cookies.map((cookie) => cookie.name),
    storage: new Set<string>(),
    caches: new Set<string>(),
    databases: new Set<string>(),
  };
  for (const page of context.pages()) {
    if (!page.url().startsWith(`${origin}/`)) {
      continue;
    }
    const names = await page.evaluate(async () => ({
      storage: [...Object.keys(window.localStorage), ...Object.keys(window.sessionStorage)],
      caches: await caches.keys(),
      databases: (await indexedDB.databases()).map((one) => String(one.name)),
    }));
    for (const kind of ['storage', 'caches', 'databases'] as const) {
      for (const name of names[kind]) {
        found[kind].add(name);
      }
    }
  }
  return {
    cookies: found.cookies,
    storage: [...found.storage],
    caches: [...found.caches],
    databases: [...found.databases],
  };
}

/** What the privacy page does not name, each with its kind. */
export function unnamed(found: StoredNames, known: KnownNames): string[] {
  const cookies = Object.values(known.cookies);
  const storage = Object.values(known.storage);
  return [
    ...found.cookies.filter((name) => !cookies.includes(name)).map((name) => `cookie ${name}`),
    ...found.storage.filter((name) => !storage.includes(name)).map((name) => `storage ${name}`),
    ...found.caches
      .filter((name) => !name.startsWith(known.cachePrefix))
      .map((name) => `cache ${name}`),
    ...found.databases.map((name) => `database ${name}`),
  ];
}
