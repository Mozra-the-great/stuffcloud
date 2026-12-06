/**
 * PDF dates (ISO 32000-1, 7.9.4): `D:YYYYMMDDHHmmSSOHH'mm'`, where everything after the year is
 * optional and the offset is `Z` (which some producers follow with `00'00'`), `+` or `-`. Files in the wild leave out the `D:`, the apostrophes
 * and the seconds, so the reader is forgiving; anything it cannot place stays as the file wrote it.
 */

const PDF_DATE =
  /^(?:D:)?(\d{4})(\d{2})?(\d{2})?(\d{2})?(\d{2})?(\d{2})?(?:(Z)(?:\d{2}'?\d{2}'?)?|([+-])(\d{2})(?:'?(\d{2})'?)?)?'?$/;

export interface PdfDate {
  readonly year: number;
  readonly month: number;
  readonly day: number;
  readonly hour: number;
  readonly minute: number;
  readonly second: number;
  /** Minutes east of UTC, or `undefined` when the date has no offset (local time of an unknown place). */
  readonly offsetMinutes: number | undefined;
}

function field(text: string | undefined, fallback: number): number {
  return text === undefined ? fallback : Number(text);
}

/** The parts of a PDF date, or `undefined` when `raw` is not one (or names a month, hour or minute that does not exist). */
export function parsePdfDate(raw: string): PdfDate | undefined {
  const match = PDF_DATE.exec(raw.trim());
  if (match === null) {
    return undefined;
  }
  const [, year, month, day, hour, minute, second, zulu, sign, offsetHour, offsetMinute] = match;
  const date: PdfDate = {
    year: Number(year),
    month: field(month, 1),
    day: field(day, 1),
    hour: field(hour, 0),
    minute: field(minute, 0),
    second: field(second, 0),
    offsetMinutes:
      zulu !== undefined
        ? 0
        : sign === undefined
          ? undefined
          : (sign === '-' ? -1 : 1) * (Number(offsetHour) * 60 + field(offsetMinute, 0)),
  };
  const daysInMonth = new Date(Date.UTC(date.year, date.month, 0)).getUTCDate();
  const valid =
    date.month >= 1 &&
    date.month <= 12 &&
    date.day >= 1 &&
    date.day <= daysInMonth &&
    date.hour <= 23 &&
    date.minute <= 59 &&
    date.second <= 59 &&
    (date.offsetMinutes === undefined || Math.abs(date.offsetMinutes) <= 23 * 60 + 59);
  return valid ? date : undefined;
}

const two = (value: number): string => String(value).padStart(2, '0');

function offsetText(minutes: number): string {
  const sign = minutes < 0 ? '-' : '+';
  const absolute = Math.abs(minutes);
  return `${sign}${two(Math.floor(absolute / 60))}:${two(absolute % 60)}`;
}

/** `2024-05-03 14:22:10 +02:00` (no offset when the file has none); the raw text when it is not a PDF date. */
export function formatPdfDate(raw: string): string {
  const date = parsePdfDate(raw);
  if (date === undefined) {
    return raw;
  }
  const day = `${String(date.year).padStart(4, '0')}-${two(date.month)}-${two(date.day)}`;
  const time = `${two(date.hour)}:${two(date.minute)}:${two(date.second)}`;
  return date.offsetMinutes === undefined
    ? `${day} ${time}`
    : `${day} ${time} ${offsetText(date.offsetMinutes)}`;
}

/** The date as XMP writes it (ISO 8601 with `T` and an offset, `Z` for UTC); `undefined` when `raw` is not a PDF date. */
export function xmpDate(raw: string): string | undefined {
  const date = parsePdfDate(raw);
  if (date === undefined) {
    return undefined;
  }
  const day = `${String(date.year).padStart(4, '0')}-${two(date.month)}-${two(date.day)}`;
  const time = `${two(date.hour)}:${two(date.minute)}:${two(date.second)}`;
  if (date.offsetMinutes === undefined) {
    return `${day}T${time}`;
  }
  return date.offsetMinutes === 0
    ? `${day}T${time}Z`
    : `${day}T${time}${offsetText(date.offsetMinutes)}`;
}
