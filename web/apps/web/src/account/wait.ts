const MINUTE = 60;
const HOUR = 60 * MINUTE;

export interface Wait {
  readonly unit: 'seconds' | 'minutes' | 'hours';
  readonly count: number;
}

/** A wait in the unit people think in, rounded up so that it is never too short. */
export function waitOf(seconds: number): Wait {
  if (seconds < MINUTE) {
    return { unit: 'seconds', count: seconds };
  }
  if (seconds < 2 * HOUR) {
    return { unit: 'minutes', count: Math.ceil(seconds / MINUTE) };
  }
  return { unit: 'hours', count: Math.ceil(seconds / HOUR) };
}
