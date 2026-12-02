import { matchingDays, YEAR_MAX, type CronField, type CronSchedule } from './cron.ts';
import { instantsOf, offsetsAround, wallTimeAt } from './time-zone.ts';

export const MIN_RUNS = 1;
export const MAX_RUNS = 50;
export const DEFAULT_RUNS = 10;

export interface NextRunsOptions {
  /** Instant (milliseconds since the epoch); only runs after it count. */
  readonly from: number;
  /** How many runs, `MIN_RUNS` to `MAX_RUNS`. */
  readonly count: number;
  /** An IANA time zone name the browser knows. */
  readonly timeZone: string;
}

export interface NextRuns {
  /** Instants in ascending order. */
  readonly runs: readonly number[];
  /** There are fewer runs than asked for because the schedule ends (or never runs). */
  readonly exhausted: boolean;
}

function numbers(field: CronField | undefined, fallback: readonly number[]): readonly number[] {
  return field === undefined ? fallback : field.values;
}

const SECOND_ZERO: readonly number[] = [0];

/** The next runs of a schedule in a time zone, wall-clock based like cron. */
export function nextRuns(schedule: CronSchedule, options: NextRunsOptions): NextRuns {
  const count = Math.min(MAX_RUNS, Math.max(MIN_RUNS, Math.trunc(options.count)));
  const start = wallTimeAt(options.from, options.timeZone);
  const seconds = numbers(schedule.second, SECOND_ZERO);
  const minutes = schedule.minute.values;
  const hours = schedule.hour.values;
  const months = schedule.month.values;
  // Stryker disable next-line ArrayDeclaration: the fallback is for a missing year field, which the test before it has ruled out
  const years = schedule.year?.wildcard === false ? numbers(schedule.year, []) : undefined;
  const repeatsEveryHour = schedule.hour.wildcard;
  const runs: number[] = [];

  for (
    let year = start.year;
    year <= YEAR_MAX &&
    // Stryker disable next-line ConditionalExpression,EqualityOperator: the loops below return as soon as `runs.length === count`, so at this test the length is always below `count`
    runs.length < count;
    year += 1
  ) {
    if (years !== undefined && !years.includes(year)) {
      continue;
    }
    for (const month of months) {
      // Stryker disable next-line ConditionalExpression,BlockStatement: a shortcut: every instant of an earlier month of the first year is not after `from`, and the test of `instant <= options.from` below drops it
      if (year === start.year && month < start.month) {
        continue;
      }
      for (const day of matchingDays(schedule, year, month)) {
        // Stryker disable next-line ConditionalExpression,BlockStatement: a shortcut: every instant of an earlier day of the first month is not after `from`, and the test of `instant <= options.from` below drops it (the other mutants of this line, which skip days of later years, are killed)
        if (year === start.year && month === start.month && day < start.day) {
          continue;
        }
        const dayStart = Date.UTC(year, month - 1, day);
        const offsets = offsetsAround(dayStart, options.timeZone);
        // On a day with a clock change the instants are collected and sorted: a repeated hour
        // puts later wall-clock times before earlier ones.
        // Stryker disable next-line ConditionalExpression: with `true` every day takes the path of a day with a clock change; on a day without one the instants come in ascending order already (the values of the fields are sorted ascending and one wall-clock time is one instant), so the sort changes nothing
        const changes = offsets.before !== offsets.after;
        const instants: number[] = [];
        for (const hour of hours) {
          for (const minute of minutes) {
            for (const second of seconds) {
              const wall = dayStart + ((hour * 60 + minute) * 60 + second) * 1000;
              const candidates = instantsOf(wall, offsets);
              // A time that happens twice runs twice only when the schedule runs in every hour.
              const taken = repeatsEveryHour ? candidates : candidates.slice(0, 1);
              for (const instant of taken) {
                if (instant <= options.from) {
                  continue;
                }
                // Stryker disable next-line ConditionalExpression: see `changes`: collecting and sorting gives the order in which the instants arrive on a day without a clock change
                if (!changes) {
                  runs.push(instant);
                  if (runs.length === count) {
                    return { runs, exhausted: false };
                  }
                } else {
                  instants.push(instant);
                }
              }
            }
          }
        }
        instants.sort((a, b) => a - b);
        for (const instant of instants) {
          runs.push(instant);
          if (runs.length === count) {
            return { runs, exhausted: false };
          }
        }
      }
    }
  }
  return { runs, exhausted: true };
}
