import { describe, expect, it } from 'vitest';
import {
  MAX_LENGTH,
  matchingDays,
  parseCron,
  type CronError,
  type CronField,
  type CronSchedule,
} from '../../src/tools/cron/cron.ts';

// Boundaries and shapes of the CRON parser that the other cron tests do not pin down (issue #162,
// StrykerJS survivors): the flags of a parsed field, the exact edge of every range, the tokens that
// only look like a Quartz special, and the days the special items select in a month.

function schedule(text: string): CronSchedule {
  const result = parseCron(text);
  if (!result.ok) {
    throw new Error(`${text}: ${JSON.stringify(result.errors)}`);
  }
  return result.schedule;
}

function errors(text: string): readonly CronError[] {
  const result = parseCron(text);
  if (result.ok) {
    throw new Error(`${text} should not parse`);
  }
  return result.errors;
}

function days(text: string, year: number, month: number): number[] {
  return matchingDays(schedule(text), year, month);
}

function flags(field: CronField): { star: boolean; wildcard: boolean; count: number } {
  return { star: field.star, wildcard: field.wildcard, count: field.values.length };
}

/** `0 .. count - 1` as a list of single values, the longest way to write a whole field. */
function every(count: number): string {
  return Array.from({ length: count }, (_, index) => String(index)).join(',');
}

describe('the flags of a parsed field', () => {
  it('a star, a range over the whole domain and a full list are all free', () => {
    expect(flags(schedule('* * * * *').minute)).toEqual({ star: true, wildcard: true, count: 60 });
    expect(flags(schedule('0-59 * * * *').minute)).toEqual({
      star: false,
      wildcard: true,
      count: 60,
    });
    expect(flags(schedule('0-29,30-59 * * * *').minute)).toEqual({
      star: false,
      wildcard: true,
      count: 60,
    });
    expect(flags(schedule(`${every(60)} * * * *`).minute)).toEqual({
      star: false,
      wildcard: true,
      count: 60,
    });
    expect(flags(schedule(`* ${every(24)} * * *`).hour)).toEqual({
      star: false,
      wildcard: true,
      count: 24,
    });
    expect(flags(schedule('* * * * */1').dayOfWeek)).toEqual({
      star: true,
      wildcard: true,
      count: 7,
    });
  });

  it('a step that skips values is not free, and keeps its star', () => {
    expect(flags(schedule('*/5 * * * *').minute)).toEqual({
      star: true,
      wildcard: false,
      count: 12,
    });
  });

  it('a list that is one short of the domain is not free', () => {
    expect(flags(schedule('1-59 * * * *').minute).wildcard).toBe(false);
    expect(flags(schedule('0-58 * * * *').minute).wildcard).toBe(false);
    expect(flags(schedule('* * 2-31 * *').dayOfMonth).wildcard).toBe(false);
    expect(flags(schedule('* * * 2-12 *').month).wildcard).toBe(false);
  });

  it('the day of week is free with its seven days, whether Sunday is 0 or 7', () => {
    expect(flags(schedule('* * * * 0-6').dayOfWeek)).toEqual({
      star: false,
      wildcard: true,
      count: 7,
    });
    expect(flags(schedule('* * * * 1-7').dayOfWeek).wildcard).toBe(true);
    expect(flags(schedule('* * * * 0,1,2,3,4,5,6').dayOfWeek).wildcard).toBe(true);
    // Six of the seven days: not free (the size of the day-of-week domain is 7, not 6).
    expect(flags(schedule('* * * * 0-5').dayOfWeek)).toEqual({
      star: false,
      wildcard: false,
      count: 6,
    });
    expect(flags(schedule('* * * * 1-6').dayOfWeek).wildcard).toBe(false);
    expect(schedule('* * * * 0-5').dayRule).toBe('dow');
    expect(flags(schedule('* * * * 7').dayOfWeek)).toEqual({
      star: false,
      wildcard: false,
      count: 1,
    });
  });

  it('a special item makes the field not free even when its plain items cover the domain', () => {
    const field = schedule('0 0 0 1-31,L * ?').dayOfMonth;
    expect(field.values).toHaveLength(31);
    expect(field.wildcard).toBe(false);
    expect(schedule('0 0 0 1-31,L * ?').dayRule).toBe('dom');
    expect(schedule('0 0 0 ? * 0-6,6L').dayOfWeek.wildcard).toBe(false);
    expect(schedule('0 0 0 ? * 0-6').dayOfWeek.wildcard).toBe(true);
  });

  it('`?` is a star', () => {
    expect(flags(schedule('0 0 0 ? * 1').dayOfMonth)).toEqual({
      star: true,
      wildcard: true,
      count: 31,
    });
    expect(flags(schedule('0 0 0 1 * ?').dayOfWeek)).toEqual({
      star: true,
      wildcard: true,
      count: 7,
    });
  });

  it('the day rule follows from the two day fields', () => {
    expect(schedule('* * * * *').dayRule).toBe('all');
    expect(schedule('* * 1-31 * *').dayRule).toBe('dom');
    expect(schedule('* * * * 0-6').dayRule).toBe('dow');
    expect(schedule('* * 1 * *').dayRule).toBe('dom');
    expect(schedule('* * * * 1').dayRule).toBe('dow');
    expect(schedule('* * */2 * 1').dayRule).toBe('and');
    expect(schedule('* * 1 * */2').dayRule).toBe('and');
    expect(schedule('* * 1 * 1').dayRule).toBe('or');
    expect(schedule('0 0 0 1-31 * 0-6').dayRule).toBe('or');
  });
});

describe('the item shapes', () => {
  it('a star with a step is `any`, `a/n` is `start` and `a-b/n` is `range`', () => {
    expect(schedule('*/5 * * * *').minute.items).toEqual([
      { kind: 'step', from: 0, to: 59, step: 5, base: 'any' },
    ]);
    expect(schedule('10/15 * * * *').minute.items).toEqual([
      { kind: 'step', from: 10, to: 59, step: 15, base: 'start' },
    ]);
    expect(schedule('0-30/10 * * * *').minute.items).toEqual([
      { kind: 'step', from: 0, to: 30, step: 10, base: 'range' },
    ]);
  });

  it('a single value and a plain range carry no step', () => {
    expect(schedule('7 * * * *').minute.items).toEqual([{ kind: 'value', value: 7 }]);
    expect(schedule('7-9 * * * *').minute.items).toEqual([{ kind: 'range', from: 7, to: 9 }]);
  });
});

describe('the length of the text', () => {
  it('takes exactly MAX_LENGTH characters and refuses one more', () => {
    const base = '* * * * *';
    const atLimit = base + ' '.repeat(MAX_LENGTH - base.length);
    expect(atLimit).toHaveLength(MAX_LENGTH);
    expect(parseCron(atLimit).ok).toBe(true);
    expect(parseCron(`${atLimit} `)).toEqual({
      ok: false,
      errors: [{ code: 'too-long', max: MAX_LENGTH }],
    });
  });
});

describe('the field of an error', () => {
  it('names the seconds field', () => {
    expect(errors('60 * * * * *')).toEqual([
      { code: 'out-of-range', field: 'second', token: '60', min: 0, max: 59 },
    ]);
    expect(errors('* * * * * * 1969')).toEqual([
      { code: 'out-of-range', field: 'year', token: '1969', min: 1970, max: 2199 },
    ]);
  });
});

describe('tokens that only look like a special', () => {
  const dayOfMonth = (token: string, fields: 'standard' | 'seconds'): readonly CronError[] =>
    errors(fields === 'standard' ? `0 0 ${token} * *` : `0 0 0 ${token} * ?`);
  const dayOfWeek = (token: string, fields: 'standard' | 'seconds'): readonly CronError[] =>
    errors(fields === 'standard' ? `0 0 * * ${token}` : `0 0 0 ? * ${token}`);

  // A token is a special only as a whole: text before or after it makes it a plain syntax error,
  // in the five-field form (where a real special would be "unsupported") as in the others.
  it.each([
    'L5',
    'LX',
    'L-5x',
    'L-1234',
    'LW5',
    'XLW',
    'XL',
    '5W5',
    'X5W',
    '5WX',
    '1234W',
    '?x',
    'x?',
    'L--1',
  ])('is a syntax error as a day of the month: %s', (token) => {
    const expected = [{ code: 'syntax', field: 'dayOfMonth', token }];
    expect(dayOfMonth(token, 'standard')).toEqual(expected);
    expect(dayOfMonth(token, 'seconds')).toEqual(expected);
  });

  it.each(['1L5', 'ABCD#2', '1#2x', '1#2#3', '#2', 'L', '?x', 'x?', '1234L', 'MONL1'])(
    'is a syntax error as a day of the week: %s',
    (token) => {
      const expected = [{ code: 'syntax', field: 'dayOfWeek', token }];
      expect(dayOfWeek(token, 'standard')).toEqual(expected);
      expect(dayOfWeek(token, 'seconds')).toEqual(expected);
    },
  );

  it('the specials themselves are unsupported in five fields and fine in six', () => {
    for (const token of ['L', 'LW', 'L-3', '15W', '?']) {
      expect(dayOfMonth(token, 'standard')).toEqual([
        { code: 'unsupported-special', field: 'dayOfMonth', token },
      ]);
      expect(parseCron(`0 0 0 ${token} * ?`).ok).toBe(true);
    }
    for (const token of ['5L', 'FRIL', '1#2', 'FRI#2', '?']) {
      expect(dayOfWeek(token, 'standard')).toEqual([
        { code: 'unsupported-special', field: 'dayOfWeek', token },
      ]);
      expect(parseCron(`0 0 0 * * ${token}`).ok).toBe(true);
    }
  });
});

describe('the edges of the Quartz specials', () => {
  it('allows L-1 to L-30 and nothing outside', () => {
    expect(parseCron('0 0 0 L-1 * ?').ok).toBe(true);
    expect(parseCron('0 0 0 L-30 * ?').ok).toBe(true);
    expect(errors('0 0 0 L-31 * ?')).toEqual([
      { code: 'out-of-range', field: 'dayOfMonth', token: 'L-31', min: 1, max: 30 },
    ]);
    expect(errors('0 0 0 L-0 * ?')).toEqual([
      { code: 'out-of-range', field: 'dayOfMonth', token: 'L-0', min: 1, max: 30 },
    ]);
  });

  it('allows the weekdays 0 to 7 before an L and refuses 8', () => {
    for (const token of ['0L', '7L', 'SUNL', 'SATL']) {
      expect(parseCron(`0 0 0 ? * ${token}`).ok).toBe(true);
    }
    expect(schedule('0 0 0 ? * 7L').dayOfWeek.items).toEqual([{ kind: 'last-dow', weekday: 0 }]);
    expect(errors('0 0 0 ? * 8L')).toEqual([
      { code: 'out-of-range', field: 'dayOfWeek', token: '8L', min: 0, max: 7 },
    ]);
  });

  it('allows the weekdays 0 to 7 before a # and refuses 8', () => {
    expect(schedule('0 0 0 ? * 7#2').dayOfWeek.items).toEqual([
      { kind: 'nth-dow', weekday: 0, nth: 2 },
    ]);
    expect(errors('0 0 0 ? * 8#2')).toEqual([
      { code: 'out-of-range', field: 'dayOfWeek', token: '8#2', min: 0, max: 7 },
    ]);
  });

  it('judges the number after the # whatever its digits: 1 to 5', () => {
    for (const nth of ['0', '6', '10', '100']) {
      expect(errors(`0 0 0 ? * 1#${nth}`)).toEqual([
        { code: 'bad-nth', field: 'dayOfWeek', token: `1#${nth}`, min: 1, max: 5 },
      ]);
    }
    expect(errors('0 0 0 ? * 1#1000')).toEqual([
      { code: 'syntax', field: 'dayOfWeek', token: '1#1000' },
    ]);
  });
});

describe('the days a special selects', () => {
  // January 2024 starts on a Monday: the 5th is a Friday, the 6th a Saturday, the 7th a Sunday.
  it('`nW` keeps a Monday and a Friday where they are', () => {
    expect(days('0 0 0 1W * ?', 2024, 1)).toEqual([1]);
    expect(days('0 0 0 5W * ?', 2024, 1)).toEqual([5]);
    expect(days('0 0 0 15W * ?', 2024, 1)).toEqual([15]);
    expect(days('0 0 0 19W * ?', 2024, 1)).toEqual([19]);
  });

  it('`nW` moves a Saturday back and a Sunday forward', () => {
    expect(days('0 0 0 6W * ?', 2024, 1)).toEqual([5]);
    expect(days('0 0 0 7W * ?', 2024, 1)).toEqual([8]);
    // Next to the edge of the month it moves the other way.
    expect(days('0 0 0 1W * ?', 2025, 2)).toEqual([3]);
  });

  it('`nW` does not run in a month that has no day n, even when day n + 1 is a Saturday or a Sunday', () => {
    // April has 30 days; "April 31" is May 1, a Saturday in 2021 and a Sunday in 2022.
    expect(days('0 0 0 31W * ?', 2021, 4)).toEqual([]);
    expect(days('0 0 0 31W * ?', 2022, 4)).toEqual([]);
    expect(days('0 0 0 31W * ?', 2024, 2)).toEqual([]);
    expect(days('0 0 0 31W * ?', 2024, 1)).toEqual([31]);
    expect(days('0 0 0 28W * ?', 2024, 2)).toEqual([28]);
  });

  it('`L-n` is n days before the last day, and not before the first', () => {
    expect(days('0 0 0 L-27 * ?', 2023, 2)).toEqual([1]);
    expect(days('0 0 0 L-28 * ?', 2023, 2)).toEqual([]);
    expect(days('0 0 0 L-30 * ?', 2023, 2)).toEqual([]);
    expect(days('0 0 0 L-30 * ?', 2024, 1)).toEqual([1]);
    expect(days('0 0 0 L-1 * ?', 2024, 1)).toEqual([30]);
  });

  it('`nL` finds the last such weekday, also when it is exactly a week before the end', () => {
    // January 2025 ends on a Friday: the last Saturday is the 25th, six days before the 31st.
    expect(days('0 0 0 ? * 6L', 2025, 1)).toEqual([25]);
    expect(days('0 0 0 ? * 5L', 2025, 1)).toEqual([31]);
    expect(days('0 0 0 ? * 7L', 2025, 1)).toEqual([26]);
    expect(days('0 0 0 ? * SUNL', 2025, 1)).toEqual([26]);
  });

  it('`n#k` finds the k-th weekday of the month, and none when there is no such one', () => {
    expect(days('0 0 0 ? * 6#4', 2025, 1)).toEqual([25]);
    expect(days('0 0 0 ? * 6#5', 2025, 1)).toEqual([]);
    expect(days('0 0 0 ? * 5#5', 2025, 1)).toEqual([31]);
    expect(days('0 0 0 ? * 0#5', 2025, 1)).toEqual([]);
  });

  it('a day of the month beyond the end of the month does not match', () => {
    expect(days('0 0 31 * *', 2024, 2)).toEqual([]);
    expect(days('0 0 29-31 * *', 2023, 2)).toEqual([]);
    expect(days('0 0 29-31 * *', 2024, 2)).toEqual([29]);
  });

  it('every day of the month for a free pair of day fields', () => {
    expect(days('0 0 * * *', 2024, 2)).toHaveLength(29);
    expect(days('0 0 */1 * *', 2023, 2)).toHaveLength(28);
  });
});
