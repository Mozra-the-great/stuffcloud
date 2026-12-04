import { describe, expect, it } from 'vitest';
import { parseCron, type CronSchedule } from '../../src/tools/cron/cron.ts';
import { explainCron } from '../../src/tools/cron/explain.ts';

// The wording of descriptions that the other explain tests do not reach (issue #162, StrykerJS
// survivors): lists that mix single values with ranges and steps, the order of those parts, the
// edge between a step and a single value, the day rules with one empty side, and the year field.

function schedule(text: string): CronSchedule {
  const result = parseCron(text);
  if (!result.ok) {
    throw new Error(`${text}: ${JSON.stringify(result.errors)}`);
  }
  return result.schedule;
}

/** Expression, English text, German text. */
const CORPUS: readonly (readonly [string, string, string])[] = [
  [
    '5/55,10-12 * * * *',
    'At minute 5 and every minute from minute 10 through 12 of every hour',
    'In Minute 5 und jede Minute von Minute 10 bis 12 jeder Stunde',
  ],
  ['5/55,20 * * * *', 'At minutes 5 and 20 of every hour', 'In den Minuten 5 und 20 jeder Stunde'],
  [
    '30-40,10-20 * * * *',
    'Every minute from minute 10 through 20 and every minute from minute 30 through 40 of every hour',
    'Jede Minute von Minute 10 bis 20 und jede Minute von Minute 30 bis 40 jeder Stunde',
  ],
  [
    '30-40,5,10-20 * * * *',
    'At minute 5, every minute from minute 10 through 20 and every minute from minute 30 through 40 of every hour',
    'In Minute 5, jede Minute von Minute 10 bis 20 und jede Minute von Minute 30 bis 40 jeder Stunde',
  ],
  [
    '5,10-20 * * * *',
    'At minute 5 and every minute from minute 10 through 20 of every hour',
    'In Minute 5 und jede Minute von Minute 10 bis 20 jeder Stunde',
  ],
  [
    '5,10/15 * * * *',
    'At minute 5 and every 15 minutes, starting at minute 10',
    'In Minute 5 und alle 15 Minuten, ab Minute 10',
  ],
  [
    '5,*/20 9 * * *',
    'At minute 5 and every 20 minutes from 09:00 through 09:59',
    'In Minute 5 und alle 20 Minuten von 09:00 bis 09:59 Uhr',
  ],
  [
    '10-20,*/30 * * * *',
    'Every 30 minutes and every minute from minute 10 through 20',
    'Alle 30 Minuten und jede Minute von Minute 10 bis 20',
  ],
  [
    '*/15 9,10 * * *',
    'Every 15 minutes, at hours 9 and 10',
    'Alle 15 Minuten, in den Stunden 9 und 10',
  ],
  [
    '* 9-10,12-13 * * *',
    'Every minute, from hour 9 through 10 and from hour 12 through 13',
    'Jede Minute, von Stunde 9 bis 10 und von Stunde 12 bis 13',
  ],
  [
    '0 0 * * 4-6',
    'At 00:00, from Thursday through Saturday',
    'Um 00:00 Uhr, von Donnerstag bis Samstag',
  ],
  ['0 0 * * 5-6', 'At 00:00, on Friday and Saturday', 'Um 00:00 Uhr, am Freitag und Samstag'],
  [
    '0 0 * * 0,5,6',
    'At 00:00, from Friday through Sunday',
    'Um 00:00 Uhr, von Freitag bis Sonntag',
  ],
  [
    '0 0 * * 1-3,5-6',
    'At 00:00, from Monday through Wednesday and on Friday and Saturday',
    'Um 00:00 Uhr, von Montag bis Mittwoch und am Freitag und Samstag',
  ],
  [
    '0 0 0 9-10,L,5-6 * ?',
    'At 00:00, on days 5 through 6 of the month, on days 9 through 10 of the month and on the last day of the month',
    'Um 00:00 Uhr, an den Tagen 5 bis 6 des Monats, an den Tagen 9 bis 10 des Monats und am letzten Tag des Monats',
  ],
  [
    '0 0 0 1,L,5-6 * ?',
    'At 00:00, on day 1 of the month, on days 5 through 6 of the month and on the last day of the month',
    'Um 00:00 Uhr, an Tag 1 des Monats, an den Tagen 5 bis 6 des Monats und am letzten Tag des Monats',
  ],
  [
    '0 0 0 1 1 ? */10',
    'At 00:00, on day 1 of the month, in January, every 10 years',
    'Um 00:00 Uhr, an Tag 1 des Monats, im Januar, alle 10 Jahre',
  ],
  [
    '0 0 0 1 1 ? 2030/5',
    'At 00:00, on day 1 of the month, in January, every 5 years, starting in 2030',
    'Um 00:00 Uhr, an Tag 1 des Monats, im Januar, alle 5 Jahre, ab 2030',
  ],
  [
    '0 0 0 1 1 ? 2030-2050/5',
    'At 00:00, on day 1 of the month, in January, every 5 years from 2030 through 2050',
    'Um 00:00 Uhr, an Tag 1 des Monats, im Januar, alle 5 Jahre von 2030 bis 2050',
  ],
  [
    '0 0 0 1 1 ? 2030,2040-2050',
    'At 00:00, on day 1 of the month, in January, in 2030 and from 2040 through 2050',
    'Um 00:00 Uhr, an Tag 1 des Monats, im Januar, im Jahr 2030 und von 2040 bis 2050',
  ],
  [
    '0 0 1-31 * */2',
    'At 00:00, on Tuesday, Thursday, Saturday and Sunday',
    'Um 00:00 Uhr, am Dienstag, Donnerstag, Samstag und Sonntag',
  ],
  [
    '0 0 0 */2 * 0-6',
    'At 00:00, on every 2nd day of the month',
    'Um 00:00 Uhr, an jedem 2. Tag des Monats',
  ],
  [
    '0 0 0 */2 * 1-3',
    'At 00:00, on every 2nd day of the month, only from Monday through Wednesday',
    'Um 00:00 Uhr, an jedem 2. Tag des Monats, nur von Montag bis Mittwoch',
  ],
  ['0 0 0 1-31 * 0-6', 'At 00:00 every day', 'Um 00:00 Uhr jeden Tag'],
  [
    '0,30 0 9 * * *',
    'At 09:00:00 and 09:00:30 every day',
    'Um 09:00:00 Uhr und 09:00:30 Uhr jeden Tag',
  ],
  [
    '0,30 0,15,30,45 0,1,2 * * *',
    'At seconds 0 and 30, at minutes 0, 15, 30 and 45, at hours 0, 1 and 2',
    'In den Sekunden 0 und 30, in den Minuten 0, 15, 30 und 45, in den Stunden 0, 1 und 2',
  ],
  ['10 * * * * *', 'At second 10 of every minute', 'In Sekunde 10 jeder Minute'],
  [
    '10 5 * * * *',
    'At second 10, at minute 5 of every hour',
    'In Sekunde 10, in Minute 5 jeder Stunde',
  ],
  [
    '0-10/10 * * * *',
    'Every 10 minutes from minute 0 through 10',
    'Alle 10 Minuten von Minute 0 bis 10',
  ],
  ['0-9/10 * * * *', 'At minute 0 of every hour', 'In Minute 0 jeder Stunde'],
  [
    '0-11/10 * * * *',
    'Every 10 minutes from minute 0 through 11',
    'Alle 10 Minuten von Minute 0 bis 11',
  ],
  ['5/55 * * * *', 'At minute 5 of every hour', 'In Minute 5 jeder Stunde'],
  ['5/54 * * * *', 'Every 54 minutes, starting at minute 5', 'Alle 54 Minuten, ab Minute 5'],
  [
    '0 0 0 1-5/2 * ?',
    'At 00:00, on every 2nd day of the month from day 1 through 5',
    'Um 00:00 Uhr, an jedem 2. Tag des Monats von Tag 1 bis 5',
  ],
  [
    '0 0 0 3/5 * ?',
    'At 00:00, on every 5th day of the month, starting on day 3',
    'Um 00:00 Uhr, an jedem 5. Tag des Monats, ab Tag 3',
  ],
  [
    '0 0 0 1-20/10 * ?',
    'At 00:00, on every 10th day of the month from day 1 through 20',
    'Um 00:00 Uhr, an jedem 10. Tag des Monats von Tag 1 bis 20',
  ],
  [
    '0 0 0 3/20 * ?',
    'At 00:00, on every 20th day of the month, starting on day 3',
    'Um 00:00 Uhr, an jedem 20. Tag des Monats, ab Tag 3',
  ],
  [
    '0 0 0 L-3 * ?',
    'At 00:00, 3 days before the last day of the month',
    'Um 00:00 Uhr, 3 Tage vor dem letzten Tag des Monats',
  ],
  [
    '0 0 0 L-1 * ?',
    'At 00:00, 1 day before the last day of the month',
    'Um 00:00 Uhr, 1 Tag vor dem letzten Tag des Monats',
  ],
  [
    '0 0 0 ? * 6L',
    'At 00:00, on the last Saturday of the month',
    'Um 00:00 Uhr, am letzten Samstag des Monats',
  ],
  [
    '0 0 0 ? * 1#2',
    'At 00:00, on the second Monday of the month',
    'Um 00:00 Uhr, am zweiten Montag des Monats',
  ],
  [
    '0 0 0 ? * 0#5',
    'At 00:00, on the fifth Sunday of the month',
    'Um 00:00 Uhr, am fünften Sonntag des Monats',
  ],
  [
    '0 0 0 15W * ?',
    'At 00:00, on the weekday nearest to day 15 of the month',
    'Um 00:00 Uhr, am Werktag, der dem 15. des Monats am nächsten liegt',
  ],
  [
    '0 0 0 LW * ?',
    'At 00:00, on the last weekday of the month',
    'Um 00:00 Uhr, am letzten Werktag des Monats',
  ],
];

describe('explainCron, boundaries and mixed lists', () => {
  it.each(CORPUS)('%s', (expression, english, german) => {
    expect(explainCron(schedule(expression), 'en')).toBe(english);
    expect(explainCron(schedule(expression), 'de')).toBe(german);
  });
});
