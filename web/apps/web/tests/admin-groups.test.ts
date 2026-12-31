import { de as kernDe, en as kernEn, SEASON_SETS } from '@mozra-the-great/kern';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { differences, errorsOf } from '../src/admin/compare.ts';
import {
  appearance,
  namesOf,
  QUOTAS,
  lifetimes,
  LIFETIMES,
  lifetimeText,
  texts,
  ARCHIVE_BOUNDS,
  ANONYMOUS_LIMITS,
  BLOCKLIST_LIMITS,
  anonymousSites,
  blocklistLimits,
  archives,
  quotas,
  reservedNames,
  SEASONS,
  seasonText,
  providerOnly,
  requiredFactor,
  FACTOR_CHOICES,
  signup,
  SIGNUP_MODES,
  tokenLimits,
  wholeNumber,
} from '../src/admin/groups.ts';
import { ADMIN_PAGES, adminPath } from '../src/admin/pages.ts';
import { i18n } from '../src/i18n/index.ts';
import { t } from '../src/i18n/pages/admin.ts';

afterEach(() => {
  i18n.setLocale('en');
});

describe('the sign-up mode', () => {
  it('knows the three modes, says each in words and nothing without one', () => {
    expect(SIGNUP_MODES).toEqual(['open', 'invite-only', 'oidc-only']);
    expect(SIGNUP_MODES.map((mode) => signup.describe({ mode }))).toEqual(
      [
        'Everybody',
        'Only people with an invitation',
        'Nobody here, only through single sign-on',
      ].map((text) => [{ label: 'admin.signup.mode', text }]),
    );
    expect(signup.describe(undefined)).toEqual([]);
    expect(signup.api.parse({ mode: 'OPEN' })).toBeUndefined();
  });

  it('goes into the form and back; without a setting only the invited can register', () => {
    expect(signup.defaults).toEqual({ mode: 'invite-only' });
    expect(signup.toDraft({ mode: 'open' })).toEqual({ mode: 'open' });
    expect(signup.toDraft(undefined)).toEqual(signup.defaults);
    expect(signup.toValue({ mode: 'open' })).toEqual({ mode: 'open' });
    expect(signup.check({ mode: 'open' })).toEqual({});
    expect(signup.invalid).toEqual({});
  });
});

describe('the reserved names', () => {
  it.each([
    ['', []],
    [' \n , ', []],
    ['Shop\nblog', ['shop', 'blog']],
    ['a, b  c,\r\n\td', ['a', 'b', 'c', 'd']],
  ])('%j', (text, names) => {
    expect(namesOf(text)).toEqual(names);
    expect(reservedNames.toValue({ names: text })).toEqual({ names });
  });

  it('goes into the form one per line', () => {
    expect(reservedNames.toDraft({ names: ['b', 'a'] })).toEqual({ names: 'b\na' });
    expect(reservedNames.toDraft(undefined)).toEqual({ names: '' });
    expect(reservedNames.defaults).toEqual({ names: [] });
    expect(reservedNames.check({ names: '?' })).toEqual({});
  });

  it('reads as a list, or as nothing', () => {
    const text = (value: { names: string[] } | undefined): string | undefined =>
      reservedNames.describe(value)[0]?.text;
    expect(text({ names: ['b', 'a'] })).toBe('b, a');
    expect(reservedNames.describe(undefined)[0]?.label).toBe('admin.names.list');
    expect([text({ names: [] }), text(undefined)]).toEqual(['Nothing', 'Nothing']);
    expect(reservedNames.api.parse({ names: 'a' })).toBeUndefined();
  });

  it('says which names are wrong, or that there are too many', () => {
    expect(reservedNames.invalid['names']?.([2, 5])).toMatch(/^Not possible: name number 2, 5\. /);
    expect(reservedNames.invalid['names']?.([])).toMatch(/^These are too many names\. /);
  });
});

describe('the limits for sites', () => {
  const START = {
    sites_per_account: 100,
    storage_megabytes: 5000,
    site_megabytes: 200,
    site_files: 5000,
    site_folders: 5000,
  };
  const TYPED = {
    sites_per_account: '100',
    storage_megabytes: '5000',
    site_megabytes: '200',
    site_files: '5000',
    site_folders: '5000',
  };

  it.each([
    ['sites_per_account', 100_000, '100,000'],
    ['storage_megabytes', 100_000_000, '100,000,000'],
    ['site_megabytes', 100_000, '100,000'],
    ['site_files', 100_000, '100,000'],
    ['site_folders', 100_000, '100,000'],
  ] as const)('%s', (name, max, most) => {
    const said = (text: string): Record<string, string | undefined> =>
      Object.fromEntries(
        Object.entries(quotas.check({ ...TYPED, [name]: text })).map(([field, say]) => [
          field,
          say?.(),
        ]),
      );
    for (const good of ['1', ` ${String(max)} `]) {
      expect(said(good)).toEqual({});
    }
    for (const bad of ['0', String(max + 1), '', '1.5']) {
      expect(said(bad)).toEqual({ [name]: `Enter a whole number from 1 to ${most}.` });
    }
    expect(quotas.invalid[name]?.([])).toBe(`Enter a whole number from 1 to ${most}.`);
    expect(quotas.api.parse({ ...START, [name]: '7' })).toBeUndefined();
  });

  it('goes into the form and back', () => {
    expect(quotas.defaults).toEqual(START);
    expect(quotas.toDraft(undefined)).toEqual(TYPED);
    expect(quotas.toDraft({ ...START, site_files: 7 })).toEqual({ ...TYPED, site_files: '7' });
    expect(quotas.toValue({ ...TYPED, site_files: ' 7' })).toEqual({ ...START, site_files: 7 });
    expect(quotas.api.parse({ ...START, meta: {} })).toEqual(START);
  });

  it('reads as sites', () => {
    const ones = {
      sites_per_account: 1,
      storage_megabytes: 1,
      site_megabytes: 1,
      site_files: 1,
      site_folders: 1,
    };
    expect(quotas.describe(ones)).toEqual([
      { label: 'admin.quotas.sites', text: '1 site' },
      { label: 'admin.quotas.storage', text: '1 MB' },
      { label: 'admin.quotas.siteSize', text: '1 MB' },
      { label: 'admin.quotas.files', text: '1 file' },
      { label: 'admin.quotas.folders', text: '1 folder' },
    ]);
    expect(quotas.describe(START).map(({ text }) => text)).toEqual([
      '100 sites',
      '5,000 MB',
      '200 MB',
      '5,000 files',
      '5,000 folders',
    ]);
    expect(quotas.describe(undefined)).toEqual([]);
  });

  it.each(QUOTAS)('$name has a hint with its largest number', ({ hint, max }) => {
    expect(t(hint, { max })).toMatch(/^From 1 to 100,000/);
  });
});

describe('the limits of API tokens', () => {
  it.each([
    ['0', false],
    ['1', true],
    [' 365 ', true],
    ['366', false],
    ['', false],
    ['1.5', false],
    ['-1', false],
    ['1e2', false],
    ['9x', false],
    ['x9', false],
  ])('%j: %s', (days, good) => {
    const errors = tokenLimits.check({ admin_max_days: days });
    expect(errors['admin_max_days']?.()).toBe(
      good ? undefined : 'Enter a whole number from 1 to 365.',
    );
  });

  it('goes into the form and back', () => {
    expect(tokenLimits.defaults).toEqual({ admin_max_days: 90 });
    expect(tokenLimits.toDraft(undefined)).toEqual({ admin_max_days: '90' });
    expect(tokenLimits.toDraft({ admin_max_days: 7 })).toEqual({ admin_max_days: '7' });
    expect(tokenLimits.toValue({ admin_max_days: ' 7' })).toEqual({ admin_max_days: 7 });
    expect(wholeNumber('007')).toBe(7);
    expect(tokenLimits.api.parse({ admin_max_days: '7' })).toBeUndefined();
    expect(tokenLimits.invalid['admin_max_days']?.([])).toBe('Enter a whole number from 1 to 365.');
  });

  it('reads as days', () => {
    expect(tokenLimits.describe({ admin_max_days: 1 })).toEqual([
      { label: 'admin.tokens.days', text: '1 day' },
    ]);
    expect(tokenLimits.describe({ admin_max_days: 90 })[0]?.text).toBe('90 days');
    expect(tokenLimits.describe(undefined)).toEqual([]);
  });
});

describe('the season', () => {
  it('offers the calendar, none and every set of kern, by the names of kern', () => {
    expect(SEASONS).toEqual(['auto', 'off', ...SEASON_SETS]);
    expect(SEASONS.slice(0, 2).map(seasonText)).toEqual(['By the calendar', 'None']);
    for (const set of SEASON_SETS) {
      expect(seasonText(set)).toBe(kernEn.themeToggle.seasons[set]);
    }
    i18n.setLocale('de');
    expect(seasonText('auto')).toBe('Nach dem Kalender');
    for (const set of SEASON_SETS) {
      expect(seasonText(set)).toBe(kernDe.themeToggle.seasons[set]);
    }
  });

  it('goes into the form and back', () => {
    expect(appearance.defaults).toEqual({ season: 'auto' });
    expect(appearance.toDraft(undefined)).toEqual(appearance.defaults);
    expect(appearance.toDraft({ season: 'pride' })).toEqual({ season: 'pride' });
    expect(appearance.toValue({ season: 'pride' })).toEqual({ season: 'pride' });
    expect(appearance.check({ season: 'pride' })).toEqual({});
    expect(appearance.api.parse({ season: 'summer' })).toBeUndefined();
    expect(appearance.describe({ season: 'off' })).toEqual([
      { label: 'admin.season.choice', text: 'None' },
    ]);
    expect(appearance.describe(undefined)).toEqual([]);
  });
});

describe('differences', () => {
  const row = (
    label: 'admin.now' | 'admin.then',
    text: string,
  ): { label: typeof label; text: string } => ({ label, text });

  it('lists what reads differently, with a word for what one side lacks', () => {
    expect(differences([row('admin.now', 'a')], [row('admin.now', 'a')], '-')).toEqual([]);
    expect(
      differences(
        [row('admin.now', 'a'), row('admin.then', 'same')],
        [row('admin.now', 'b'), row('admin.then', 'same')],
        '-',
      ),
    ).toEqual([{ label: 'admin.now', before: 'a', after: 'b' }]);
    expect(differences([row('admin.now', 'a')], [row('admin.then', 'b')], '-')).toEqual([
      { label: 'admin.now', before: 'a', after: '-' },
      { label: 'admin.then', before: '-', after: 'b' },
    ]);
  });
});

describe('errorsOf', () => {
  const texts = (...fields: string[]): Record<string, string | undefined> | undefined => {
    const errors = errorsOf(reservedNames, new Map(fields.map((field) => [field, 'x'])));
    return (
      errors && Object.fromEntries(Object.entries(errors).map(([name, text]) => [name, text?.()]))
    );
  };

  it('counts the places of a list from 1', () => {
    expect(texts('names/0', 'names/11')).toEqual({
      names: reservedNames.invalid['names']?.([1, 12]),
    });
    expect(texts('names')).toEqual({ names: reservedNames.invalid['names']?.([]) });
    expect(texts('names/x1', 'names/1x')).toEqual({ names: reservedNames.invalid['names']?.([]) });
  });

  it('knows no text for another field, or for none', () => {
    expect(texts('extra')).toBeUndefined();
    expect(texts('names', 'extra')).toBeUndefined();
    expect(texts()).toBeUndefined();
  });
});

describe('the lifetimes of sites', () => {
  const START = { default_lifetime: '30d', max_days: 365, grace_days: 7 } as const;
  const TYPED = { default_lifetime: '30d', max_days: '365', grace_days: '7' };

  it.each([
    ['max_days', 30, 3650, '30 to 3,650'],
    ['grace_days', 1, 90, '1 to 90'],
  ] as const)('%s', (name, min, max, range) => {
    const said = (text: string): (readonly [string, string | undefined])[] =>
      Object.entries(lifetimes.check({ ...TYPED, [name]: text })).map(([field, say]) => [
        field,
        say?.(),
      ]);
    for (const good of [String(min), ` ${String(max)} `]) {
      expect(said(good)).toEqual([]);
    }
    for (const bad of [String(min - 1), String(max + 1), '', '40.5']) {
      expect(said(bad)).toEqual([[name, `Enter a whole number from ${range}.`]]);
    }
    expect(lifetimes.invalid[name]?.([])).toBe(`Enter a whole number from ${range}.`);
    expect(lifetimes.api.parse({ ...START, [name]: '40' })).toBeUndefined();
  });

  it('go into the form and back', () => {
    const other = { default_lifetime: 'permanent', max_days: 40, grace_days: 2 } as const;
    expect(lifetimes.defaults).toEqual(START);
    expect(lifetimes.toDraft(undefined)).toEqual(TYPED);
    expect(lifetimes.toDraft(other)).toEqual({
      default_lifetime: 'permanent',
      max_days: '40',
      grace_days: '2',
    });
    expect(lifetimes.toValue({ ...TYPED, max_days: ' 40', grace_days: '2 ' })).toEqual({
      ...START,
      max_days: 40,
      grace_days: 2,
    });
    expect(lifetimes.api.parse({ ...other, meta: {} })).toEqual(other);
    expect(lifetimes.api.parse({ ...START, default_lifetime: '2d' })).toBeUndefined();
  });

  it('read as times', () => {
    expect(LIFETIMES.map(lifetimeText)).toEqual([
      '1 hour',
      '1 day',
      '7 days',
      '30 days',
      'Without an end',
    ]);
    expect(lifetimes.describe({ ...START, grace_days: 1 })).toEqual([
      { label: 'admin.lifetimes.first', text: '30 days' },
      { label: 'admin.lifetimes.latest', text: '365 days' },
      { label: 'admin.lifetimes.grace', text: '1 day' },
    ]);
    expect(lifetimes.describe(undefined)).toEqual([]);
  });
});

describe('the settings of texts', () => {
  const START = {
    max_files: 50,
    file_kilobytes: 1000,
    text_kilobytes: 2000,
    pictures: true,
  } as const;
  const TYPED = {
    max_files: '50',
    file_kilobytes: '1000',
    text_kilobytes: '2000',
    pictures: true,
  };

  it.each([
    ['max_files', 200, '200'],
    ['file_kilobytes', 10_000, '10,000'],
    ['text_kilobytes', 10_000, '10,000'],
  ] as const)('%s', (name, max, most) => {
    const said = (text: string): (readonly [string, string | undefined])[] =>
      Object.entries(texts.check({ ...TYPED, [name]: text })).map(([field, say]) => [
        field,
        say?.(),
      ]);
    for (const good of ['1', ` ${String(max)} `]) {
      expect(said(good)).toEqual([]);
    }
    for (const bad of ['0', String(max + 1), '', '1.5']) {
      expect(said(bad)).toEqual([[name, `Enter a whole number from 1 to ${most}.`]]);
    }
    expect(texts.invalid[name]?.([])).toBe(`Enter a whole number from 1 to ${most}.`);
    expect(texts.api.parse({ ...START, [name]: '4' })).toBeUndefined();
  });

  it('go into the form and back', () => {
    const other = { max_files: 5, file_kilobytes: 6, text_kilobytes: 7, pictures: false } as const;
    expect(texts.defaults).toEqual(START);
    expect(texts.toDraft(undefined)).toEqual(TYPED);
    expect(texts.toDraft(other)).toEqual({
      max_files: '5',
      file_kilobytes: '6',
      text_kilobytes: '7',
      pictures: false,
    });
    expect(
      texts.toValue({
        max_files: ' 5',
        file_kilobytes: '6 ',
        text_kilobytes: '7',
        pictures: false,
      }),
    ).toEqual(other);
    expect(texts.api.parse({ ...other, meta: {} })).toEqual(other);
    expect(texts.api.parse({ ...START, pictures: 'yes' })).toBeUndefined();
  });

  it('read as words', () => {
    expect(texts.describe({ ...START, max_files: 1 })).toEqual([
      { label: 'admin.texts.files', text: '1 file' },
      { label: 'admin.texts.fileSize', text: '1,000 KB' },
      { label: 'admin.texts.textSize', text: '2,000 KB' },
      { label: 'admin.texts.pictures', text: 'Allowed' },
    ]);
    expect(texts.describe({ ...START, pictures: false }).at(-1)?.text).toBe('Not allowed');
    expect(texts.describe(undefined)).toEqual([]);
  });
});

describe('the settings of archives', () => {
  const TYPED = { ratio: '100', at_once: '8', at_once_per_account: '1' };
  const said = (draft: Partial<typeof TYPED>): readonly (readonly [string, string | undefined])[] =>
    Object.entries(archives.check({ ...TYPED, ...draft })).map(([field, say]) => [field, say?.()]);

  it.each([
    ['ratio', 20, 1000, 'Enter a whole number from 20 to 1,000.'],
    ['at_once', 1, 16, 'Enter a whole number from 1 to 16.'],
    [
      'at_once_per_account',
      1,
      4,
      'Enter a whole number from 1 to 4, and no more than for all accounts together.',
    ],
  ] as const)('%s', (name, min, max, text) => {
    for (const good of [String(min), ` ${String(max)} `]) {
      expect(said({ [name]: good })).toEqual([]);
    }
    for (const bad of [String(min - 1), String(max + 1), '', '1.5']) {
      expect(said({ [name]: bad })).toEqual([[name, text]]);
    }
    expect(archives.invalid[name]?.([])).toBe(text);
    expect(archives.api.parse({ ...archives.defaults, [name]: '4' })).toBeUndefined();
  });

  it('gives one account no more than all together', () => {
    expect(said({ at_once: '2', at_once_per_account: '2' })).toEqual([]);
    expect(said({ at_once: '2', at_once_per_account: '3' })).toEqual([
      ['at_once_per_account', expect.stringContaining('no more than for all accounts')],
    ]);
    // Only the number that is wrong is blamed.
    expect(said({ at_once: 'x', at_once_per_account: '3' }).map(([name]) => name)).toEqual([
      'at_once',
    ]);
    expect(said({ ratio: '1000', at_once: '20', at_once_per_account: '1' }).length).toBe(1);
  });

  it('has the bounds of the server', () => {
    const root = resolve(import.meta.dirname, '../../../..');
    const document = JSON.parse(readFileSync(resolve(root, 'docs/api/openapi.json'), 'utf8')) as {
      components: {
        schemas: {
          ArchiveSettings: { properties: Record<string, { minimum: number; maximum: number }> };
        };
      };
    };
    const { properties } = document.components.schemas.ArchiveSettings;
    expect(
      Object.fromEntries(
        Object.entries(properties).map(([name, { minimum: min, maximum: max }]) => [
          name,
          { min, max },
        ]),
      ),
    ).toEqual(ARCHIVE_BOUNDS);
  });

  it('go into the form and back', () => {
    const other = { ratio: 50, at_once: 4, at_once_per_account: 2 };
    expect(archives.defaults).toEqual({ ratio: 100, at_once: 8, at_once_per_account: 1 });
    expect(archives.toDraft(undefined)).toEqual(TYPED);
    expect(archives.toDraft(other)).toEqual({
      ratio: '50',
      at_once: '4',
      at_once_per_account: '2',
    });
    expect(archives.toValue({ ratio: ' 50', at_once: '4 ', at_once_per_account: '2' })).toEqual(
      other,
    );
    expect(archives.api.parse({ ...other, meta: {} })).toEqual(other);
  });

  it('read as words', () => {
    expect(archives.describe({ ratio: 1000, at_once: 8, at_once_per_account: 1 })).toEqual([
      { label: 'admin.archives.ratio', text: '1,000 times' },
      { label: 'admin.archives.atOnce', text: '8 archives' },
      { label: 'admin.archives.ownAtOnce', text: '1 archive' },
    ]);
    expect(archives.describe(undefined)).toEqual([]);
  });
});

describe('the settings of sites without an account', () => {
  const START = {
    max_days: 30,
    site_megabytes: 10,
    site_files: 100,
    site_folders: 100,
    sites: 100,
    storage_megabytes: 1000,
  };
  const TYPED = {
    max_days: '30',
    site_megabytes: '10',
    site_files: '100',
    site_folders: '100',
    sites: '100',
    storage_megabytes: '1000',
  };

  it.each([
    ['max_days', 365, '365'],
    ['site_megabytes', 1000, '1,000'],
    ['site_files', 10_000, '10,000'],
    ['site_folders', 10_000, '10,000'],
    ['sites', 10_000, '10,000'],
    ['storage_megabytes', 1_000_000, '1,000,000'],
  ] as const)('%s', (name, max, most) => {
    const said = (text: string): (readonly [string, string | undefined])[] =>
      Object.entries(anonymousSites.check({ ...TYPED, [name]: text })).map(([field, say]) => [
        field,
        say?.(),
      ]);
    for (const good of ['1', ` ${String(max)} `]) {
      expect(said(good)).toEqual([]);
    }
    for (const bad of ['0', String(max + 1), '', '1.5']) {
      expect(said(bad)).toEqual([[name, `Enter a whole number from 1 to ${most}.`]]);
    }
    expect(anonymousSites.invalid[name]?.([])).toBe(`Enter a whole number from 1 to ${most}.`);
    expect(anonymousSites.api.parse({ ...START, [name]: '4' })).toBeUndefined();
  });

  it('have the bounds of the server', () => {
    const root = resolve(import.meta.dirname, '../../../..');
    const document = JSON.parse(readFileSync(resolve(root, 'docs/api/openapi.json'), 'utf8')) as {
      components: {
        schemas: {
          AnonymousSites: { properties: Record<string, { minimum: number; maximum: number }> };
        };
      };
    };
    const { properties } = document.components.schemas.AnonymousSites;
    expect(
      Object.fromEntries(
        Object.entries(properties).map(([name, { minimum: min, maximum: max }]) => [
          name,
          { min, max },
        ]),
      ),
    ).toEqual(Object.fromEntries(ANONYMOUS_LIMITS.map(({ name, max }) => [name, { min: 1, max }])));
  });

  it('go into the form and back', () => {
    const other = {
      max_days: 1,
      site_megabytes: 2,
      site_files: 3,
      site_folders: 4,
      sites: 5,
      storage_megabytes: 6,
    };
    expect(anonymousSites.defaults).toEqual(START);
    expect(anonymousSites.toDraft(undefined)).toEqual(TYPED);
    expect(anonymousSites.toDraft(other)).toEqual({
      max_days: '1',
      site_megabytes: '2',
      site_files: '3',
      site_folders: '4',
      sites: '5',
      storage_megabytes: '6',
    });
    expect(anonymousSites.toValue({ ...anonymousSites.toDraft(other), sites: ' 5 ' })).toEqual(
      other,
    );
    expect(anonymousSites.api.parse({ ...other, meta: {} })).toEqual(other);
  });

  it('read as words', () => {
    expect(anonymousSites.describe({ ...START, max_days: 1 })).toEqual([
      { label: 'admin.anonymous.days', text: '1 day' },
      { label: 'admin.quotas.siteSize', text: '10 MB' },
      { label: 'admin.quotas.files', text: '100 files' },
      { label: 'admin.quotas.folders', text: '100 folders' },
      { label: 'admin.anonymous.sites', text: '100 sites' },
      { label: 'admin.anonymous.storage', text: '1,000 MB' },
    ]);
    expect(anonymousSites.describe(undefined)).toEqual([]);
  });

  it('have a hint each that is about them', () => {
    expect(ANONYMOUS_LIMITS.map(({ hint }) => hint)).toEqual([
      'admin.anonymous.daysHint',
      'admin.quotas.siteSizeHint',
      'admin.quotas.filesHint',
      'admin.quotas.foldersHint',
      'admin.anonymous.sitesHint',
      'admin.anonymous.storageHint',
    ]);
  });
});

describe('the limits of the blocklist', () => {
  const START = { hashes: 10_000, paths: 100, texts: 50 };

  it('are read, checked and shown', () => {
    expect(blocklistLimits.defaults).toEqual(START);
    expect(blocklistLimits.toDraft(undefined)).toEqual({
      hashes: '10000',
      paths: '100',
      texts: '50',
    });
    expect(blocklistLimits.api.parse({ ...START, meta: {} })).toEqual(START);
    expect(blocklistLimits.api.parse({ ...START, texts: '50' })).toBeUndefined();
    const bad = { hashes: '100001', paths: '1001', texts: '201' };
    expect(Object.values(blocklistLimits.check(bad)).map((say) => say?.())).toEqual([
      'Enter a whole number from 1 to 100,000.',
      'Enter a whole number from 1 to 1,000.',
      'Enter a whole number from 1 to 200.',
    ]);
    expect(blocklistLimits.check({ hashes: '100000', paths: '1000', texts: '200' })).toEqual({});
    expect(blocklistLimits.describe({ ...START, texts: 1 })).toEqual([
      { label: 'admin.blocklist.hashes', text: '10,000 files' },
      { label: 'admin.blocklist.paths', text: '100 file names' },
      { label: 'admin.blocklist.texts', text: '1 text' },
    ]);
  });

  it('have the bounds of the server and a hint each', () => {
    const root = resolve(import.meta.dirname, '../../../..');
    const document = JSON.parse(readFileSync(resolve(root, 'docs/api/openapi.json'), 'utf8')) as {
      components: {
        schemas: {
          BlocklistLimits: { properties: Record<string, { minimum: number; maximum: number }> };
        };
      };
    };
    const { properties } = document.components.schemas.BlocklistLimits;
    expect(
      Object.entries(properties).map(([name, { minimum, maximum }]) => [name, minimum, maximum]),
    ).toEqual(BLOCKLIST_LIMITS.map(({ name, max }) => [name, 1, max]));
    expect(BLOCKLIST_LIMITS.map(({ hint }) => hint)).toEqual([
      'admin.blocklist.hashesHint',
      'admin.blocklist.pathsHint',
      'admin.blocklist.textsHint',
    ]);
  });
});

describe('who needs a second factor', () => {
  const nobody = { required_for: 'nobody', deadline_days: 30 } as const;
  const admins = { required_for: 'administrators', deadline_days: 14 } as const;
  const everybody = { required_for: 'everybody', deadline_days: 1 } as const;

  it('is read, shown and written as it is', () => {
    expect(
      FACTOR_CHOICES.map((one) => requiredFactor.describe({ ...admins, required_for: one })),
    ).toEqual(
      ['Nobody', 'Admins', 'Everybody'].map((text) => [
        { label: 'admin.factor.who', text },
        { label: 'admin.factor.days', text: '14 days' },
      ]),
    );
    expect(requiredFactor.describe(everybody)[1]?.text).toBe('1 day');
    expect(requiredFactor.describe(undefined)).toEqual([]);
    expect(requiredFactor.api.parse(admins)).toEqual(admins);
    expect(requiredFactor.api.parse({ ...admins, required_for: 'moderators' })).toBeUndefined();
    expect(requiredFactor.api.parse({ ...admins, deadline_days: '14' })).toBeUndefined();
    expect(requiredFactor.defaults).toEqual(nobody);
    expect(requiredFactor.toDraft(everybody)).toEqual({
      required_for: 'everybody',
      deadline_days: '1',
    });
    expect(requiredFactor.toDraft(undefined)).toEqual({
      required_for: 'nobody',
      deadline_days: '30',
    });
    expect(requiredFactor.toValue({ ...admins, deadline_days: ' 14 ' })).toEqual(admins);
  });

  it('gives from a day to a year', () => {
    const problemOf = (days: string): string | undefined =>
      requiredFactor.check({ required_for: 'nobody', deadline_days: days })['deadline_days']?.();
    for (const fine of ['1', '30', '365']) {
      expect(problemOf(fine)).toBeUndefined();
    }
    const text = 'Enter a whole number from 1 to 365.';
    for (const wrong of ['', '0', '366', '-1', '1.5', 'x']) {
      expect(problemOf(wrong)).toBe(text);
    }
    expect(requiredFactor.invalid['deadline_days']?.([])).toBe(text);
  });

  it('is asked about when more people would need one', () => {
    const all = [nobody, admins, everybody];
    expect(
      all.map((before) => all.map((after) => requiredFactor.asksFirst?.when(before, after))),
    ).toEqual([
      [false, true, true],
      [false, false, true],
      [false, false, false],
    ]);
  });
});

describe('the accounts of the provider only', () => {
  const few = { access_days: 1, new_accounts: true };

  it('is read, shown and written as it is', () => {
    expect(providerOnly.api.parse(few)).toEqual(few);
    expect(providerOnly.api.parse({ ...few, access_days: '1' })).toBeUndefined();
    expect(providerOnly.api.parse({ ...few, new_accounts: null })).toBeUndefined();
    expect(providerOnly.defaults).toEqual({ access_days: 7, new_accounts: false });
    expect(providerOnly.toDraft(few)).toEqual({ access_days: '1', new_accounts: true });
    expect(providerOnly.toDraft(undefined)).toEqual({ access_days: '7', new_accounts: false });
    expect(providerOnly.toValue({ access_days: ' 14 ', new_accounts: true })).toEqual({
      access_days: 14,
      new_accounts: true,
    });
    expect(providerOnly.describe(few)).toEqual([
      { label: 'admin.provider.days', text: '1 day' },
      { label: 'admin.provider.fresh', text: 'Yes' },
    ]);
    expect(providerOnly.describe(providerOnly.defaults).map(({ text }) => text)).toEqual([
      '7 days',
      'No',
    ]);
    expect(providerOnly.describe(undefined)).toEqual([]);
  });

  it('gives from a day to ninety', () => {
    const problemOf = (days: string): string | undefined =>
      providerOnly.check({ access_days: days, new_accounts: false })['access_days']?.();
    for (const fine of ['1', '7', '90']) {
      expect(problemOf(fine)).toBeUndefined();
    }
    const text = 'Enter a whole number from 1 to 90.';
    for (const wrong of ['', '0', '91', '-1', '1.5', 'x']) {
      expect(problemOf(wrong)).toBe(text);
    }
    expect(providerOnly.invalid['access_days']?.([])).toBe(text);
  });
});

describe('the pages of the admin area', () => {
  it('have an address each, and a component', async () => {
    expect(ADMIN_PAGES.map(adminPath)).toEqual([
      '/admin/users',
      '/admin/sign-up',
      '/admin/second-factor',
      '/admin/single-sign-on',
      '/admin/provider-only',
      '/admin/invitations',
      '/admin/reset-link',
      '/admin/mail',
      '/admin/secrets',
      '/admin/reserved-names',
      '/admin/zones',
      '/admin/quotas',
      '/admin/usage',
      '/admin/reports',
      '/admin/blocklist',
      '/admin/lifetimes',
      '/admin/texts',
      '/admin/archives',
      '/admin/anonymous-sites',
      '/admin/service-accounts',
      '/admin/tokens',
      '/admin/token-limits',
      '/admin/tools',
      '/admin/legal',
      '/admin/audit',
      '/admin/season',
    ]);
    expect(ADMIN_PAGES.map(({ title, about }) => [title, about])).toEqual(
      [
        'people',
        'signup',
        'factor',
        'sso',
        'provider',
        'invite',
        'resetLink',
        'smtp',
        'secrets',
        'names',
        'zones',
        'quotas',
        'usage',
        'reports',
        'blocklist',
        'lifetimes',
        'texts',
        'archives',
        'anonymous',
        'service',
        'token',
        'tokens',
        'tools',
        'legal',
        'audit',
        'season',
      ].map((name) => [`admin.${name}.title`, `admin.${name}.about`]),
    );
    for (const page of ADMIN_PAGES) {
      expect(typeof (await page.load()).default).toBe('function');
    }
  });
});
