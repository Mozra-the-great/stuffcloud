import { afterEach, describe, expect, it, vi } from 'vitest';
import { instantsOf, listTimeZones } from '../../src/tools/cron/time-zone.ts';

// What the other time-zone tests leave open (issue #162, StrykerJS survivors): the exact list that
// stands in when the browser cannot list its zones, the argument the browser is asked with, a modern
// name the browser does not know, the cache of formatters, and wall times before 1970.

const HOUR = 3_600_000;

const FALLBACK_AND_MODERN = [
  'Africa/Cairo',
  'Africa/Johannesburg',
  'Africa/Lagos',
  'America/Anchorage',
  'America/Argentina/Buenos_Aires',
  'America/Chicago',
  'America/Denver',
  'America/Los_Angeles',
  'America/Mexico_City',
  'America/New_York',
  'America/Nuuk',
  'America/Sao_Paulo',
  'America/Toronto',
  'Asia/Dubai',
  'Asia/Ho_Chi_Minh',
  'Asia/Hong_Kong',
  'Asia/Kathmandu',
  'Asia/Kolkata',
  'Asia/Seoul',
  'Asia/Shanghai',
  'Asia/Singapore',
  'Asia/Tokyo',
  'Asia/Yangon',
  'Atlantic/Faroe',
  'Australia/Sydney',
  'Europe/Berlin',
  'Europe/Istanbul',
  'Europe/Kyiv',
  'Europe/London',
  'Europe/Madrid',
  'Europe/Moscow',
  'Europe/Paris',
  'Pacific/Auckland',
  'Pacific/Honolulu',
  'Pacific/Kanton',
];

type Supported = ((key: string) => string[]) | undefined;

function withSupportedValues(replacement: Supported, run: () => void): void {
  const intl = Intl as unknown as { supportedValuesOf?: unknown };
  const original = intl.supportedValuesOf;
  intl.supportedValuesOf = replacement;
  try {
    run();
  } finally {
    intl.supportedValuesOf = original;
  }
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.resetModules();
});

describe('listTimeZones without a list from the browser', () => {
  it('offers exactly the fallback zones and the modern names, UTC first', () => {
    withSupportedValues(undefined, () => {
      expect(listTimeZones()).toEqual(['UTC', ...FALLBACK_AND_MODERN]);
    });
  });

  it('asks the browser for its time zones', () => {
    withSupportedValues(
      (key) => {
        if (key !== 'timeZone') {
          throw new RangeError(`invalid key: ${key}`);
        }
        return ['Europe/Berlin'];
      },
      () => {
        const zones = listTimeZones();
        expect(zones).toContain('Europe/Berlin');
        // The fallback list has Tokyo; the browser's answer does not.
        expect(zones).not.toContain('Asia/Tokyo');
      },
    );
  });
});

describe('a modern name the browser does not know', () => {
  it('is not offered', async () => {
    vi.resetModules();
    const RealFormat = Intl.DateTimeFormat;
    vi.spyOn(Intl, 'DateTimeFormat').mockImplementation(function (
      locales?: string | string[],
      options?: Intl.DateTimeFormatOptions,
    ) {
      if (options?.timeZone === 'Pacific/Kanton') {
        throw new RangeError('Invalid time zone specified: Pacific/Kanton');
      }
      return new RealFormat(locales, options);
    } as unknown as typeof Intl.DateTimeFormat);
    const fresh = await import('../../src/tools/cron/time-zone.ts');
    withSupportedValues(
      () => ['Europe/Berlin'],
      () => {
        const zones = fresh.listTimeZones();
        expect(zones).toContain('Europe/Kyiv');
        expect(zones).not.toContain('Pacific/Kanton');
      },
    );
  });
});

describe('the formatter of a zone', () => {
  it('is made once and kept', async () => {
    vi.resetModules();
    const RealFormat = Intl.DateTimeFormat;
    const made: (string | undefined)[] = [];
    vi.spyOn(Intl, 'DateTimeFormat').mockImplementation(function (
      locales?: string | string[],
      options?: Intl.DateTimeFormatOptions,
    ) {
      made.push(options?.timeZone);
      return new RealFormat(locales, options);
    } as unknown as typeof Intl.DateTimeFormat);
    const fresh = await import('../../src/tools/cron/time-zone.ts');
    expect(fresh.isTimeZone('Asia/Tokyo')).toBe(true);
    expect(fresh.isTimeZone('Asia/Tokyo')).toBe(true);
    fresh.wallTimeAt(0, 'Asia/Tokyo');
    fresh.offsetAt(0, 'Asia/Tokyo');
    expect(made.filter((zone) => zone === 'Asia/Tokyo')).toHaveLength(1);
    fresh.wallTimeAt(0, 'Asia/Seoul');
    expect(made.filter((zone) => zone === 'Asia/Seoul')).toHaveLength(1);
  });
});

describe('instantsOf for a wall time before 1970', () => {
  it('lists the two instants of a repeated time, earlier first', () => {
    // The clock goes back by one hour at -101.5 hours (from 2 hours east of Greenwich to 1 hour east).
    const offsets = { before: 2 * HOUR, after: HOUR, at: -101.5 * HOUR };
    expect(instantsOf(-100 * HOUR, offsets)).toEqual([-102 * HOUR, -101 * HOUR]);
  });
});
