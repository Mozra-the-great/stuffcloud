/** A period in the largest unit that needs no fraction, for `Intl.NumberFormat`. */
export interface Period {
  readonly value: number;
  readonly unit: 'minute' | 'hour' | 'day';
}

const HOUR = 60;
const DAY = 24 * HOUR;

/** One day stays "24 hours": it reads better next to other hours. */
export function periodOf(minutes: number): Period {
  if (minutes > DAY && minutes % DAY === 0) {
    return { value: minutes / DAY, unit: 'day' };
  }
  return minutes % HOUR === 0
    ? { value: minutes / HOUR, unit: 'hour' }
    : { value: minutes, unit: 'minute' };
}

export function hours(count: number): Period {
  return periodOf(count * HOUR);
}

export function days(count: number): Period {
  return { value: count, unit: 'day' };
}
