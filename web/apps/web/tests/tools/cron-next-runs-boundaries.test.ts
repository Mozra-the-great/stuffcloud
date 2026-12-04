import { describe, expect, it } from 'vitest';
import { parseCron, type CronSchedule } from '../../src/tools/cron/cron.ts';
import { nextRuns } from '../../src/tools/cron/next-runs.ts';

// Cases of `nextRuns` that the other next-runs tests do not pin down (issue #162, StrykerJS
// survivors): a start inside a month with earlier days in later years, and the `exhausted` flag on a
// day with a clock change.

function schedule(text: string): CronSchedule {
  const result = parseCron(text);
  if (!result.ok) {
    throw new Error(`${text}: ${JSON.stringify(result.errors)}`);
  }
  return result.schedule;
}

function runs(
  text: string,
  from: number,
  count: number,
  timeZone = 'UTC',
): { readonly list: string[]; readonly exhausted: boolean } {
  const result = nextRuns(schedule(text), { from, count, timeZone });
  return {
    list: result.runs.map((instant) => new Date(instant).toISOString().slice(0, 19) + 'Z'),
    exhausted: result.exhausted,
  };
}

describe('the start of the search', () => {
  it('finds an earlier day of the start month in the following years', () => {
    // The 1st of June is before the start (the 15th) this year, but not next year.
    expect(runs('0 0 1 6 *', Date.UTC(2026, 5, 15, 12), 3)).toEqual({
      list: ['2027-06-01T00:00:00Z', '2028-06-01T00:00:00Z', '2029-06-01T00:00:00Z'],
      exhausted: false,
    });
    expect(runs('0 0 3,20 6 *', Date.UTC(2026, 5, 15, 12), 3).list).toEqual([
      '2026-06-20T00:00:00Z',
      '2027-06-03T00:00:00Z',
      '2027-06-20T00:00:00Z',
    ]);
  });

  it('finds an earlier month in the following year', () => {
    expect(runs('0 0 1 3 *', Date.UTC(2026, 5, 15), 2).list).toEqual([
      '2027-03-01T00:00:00Z',
      '2028-03-01T00:00:00Z',
    ]);
  });

  it('lists the years of a Quartz year field only, and runs out after the last', () => {
    expect(runs('0 0 0 1 1 ? 2027,2029', Date.UTC(2026, 5, 15), 5)).toEqual({
      list: ['2027-01-01T00:00:00Z', '2029-01-01T00:00:00Z'],
      exhausted: true,
    });
  });
});

describe('the exhausted flag on a day with a clock change', () => {
  const berlin = 'Europe/Berlin';

  it('is false when the last run asked for is on the day of the change forward', () => {
    // 2026-03-29: the clock goes from 02:00 to 03:00 in Berlin.
    expect(runs('0 12 * * *', Date.UTC(2026, 2, 28, 23, 30), 1, berlin)).toEqual({
      list: ['2026-03-29T10:00:00Z'],
      exhausted: false,
    });
    expect(runs('0 1,4 * * *', Date.UTC(2026, 2, 28, 23, 30), 2, berlin)).toEqual({
      list: ['2026-03-29T00:00:00Z', '2026-03-29T02:00:00Z'],
      exhausted: false,
    });
  });

  it('is false when the last run asked for is on the day of the change back', () => {
    // 2026-10-25: the clock goes from 03:00 back to 02:00 in Berlin, so 02:30 happens twice.
    expect(runs('30 * * * *', Date.UTC(2026, 9, 24, 22, 45), 3, berlin)).toEqual({
      list: ['2026-10-24T23:30:00Z', '2026-10-25T00:30:00Z', '2026-10-25T01:30:00Z'],
      exhausted: false,
    });
    expect(runs('0 12 * * *', Date.UTC(2026, 9, 24, 23, 30), 1, berlin)).toEqual({
      list: ['2026-10-25T11:00:00Z'],
      exhausted: false,
    });
  });

  it('is true when the schedule ends before the count is reached', () => {
    expect(runs('0 0 0 25 10 ? 2026', Date.UTC(2026, 9, 24), 3, berlin)).toEqual({
      list: ['2026-10-24T22:00:00Z'],
      exhausted: true,
    });
  });
});
