/**
 * The two details of a picture a visitor can choose to keep when it is converted: who made it and
 * who holds the rights (issue #285, ADR 0028). They are read as text and written into a new block of
 * their own (`exif-credits.ts`), never copied as bytes, so nothing that stood next to them comes along.
 */

export const CREDIT_FIELDS = ['author', 'copyright'] as const;
export type CreditField = (typeof CREDIT_FIELDS)[number];

/** What was found: a field that is missing was not in the file. */
export type Credits = Readonly<Partial<Record<CreditField, string>>>;

/** Which of them the visitor wants to keep. Nothing is the default. */
export type KeepCredits = Readonly<Record<CreditField, boolean>>;

/** The most characters of one field that are kept (a longer text is cut and ends with an ellipsis). */
export const MAX_CREDIT_CHARS = 300;

/** What nobody sees: format characters (text direction, tags), broken surrogates and private characters. The two joiners stay, some scripts need them. */
const INVISIBLE = /(?![\u200c\u200d])[\p{Cf}\p{Cs}\p{Co}]/gu;
/** Line breaks, tabs, control characters and runs of spaces become one space. */
const GAPS = /[\s\p{Cc}]+/gu;

/** One line of plain text from the texts found for a field (several authors are joined), or `undefined` when nothing is left. */
export function cleanCredit(texts: readonly string[]): string | undefined {
  const line = texts
    .map((text) => text.replace(INVISIBLE, '').replace(GAPS, ' ').trim())
    .filter((text) => text !== '')
    .join('; ');
  if (line === '') {
    return undefined;
  }
  const chars = Array.from(line);
  return chars.length > MAX_CREDIT_CHARS
    ? `${chars.slice(0, MAX_CREDIT_CHARS - 1).join('')}…`
    : line;
}

/** Text of a block that does not say its encoding for sure: UTF-8 when it is valid UTF-8, else Windows-1252 (which has a character for every byte). */
export function decodeText(bytes: Uint8Array): string {
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return new TextDecoder('windows-1252').decode(bytes);
  }
}

/** The fields that have a text after cleaning. */
export function creditsOf(texts: Readonly<Record<CreditField, readonly string[]>>): Credits {
  const found: Partial<Record<CreditField, string>> = {};
  for (const field of CREDIT_FIELDS) {
    const text = cleanCredit(texts[field]);
    if (text !== undefined) {
      found[field] = text;
    }
  }
  return found;
}

/** The wanted fields, each from the first source that has it. */
export function pickCredits(sources: readonly Credits[], keep: KeepCredits): Credits {
  const picked: Partial<Record<CreditField, string>> = {};
  for (const field of CREDIT_FIELDS) {
    const text = sources.find((source) => source[field] !== undefined)?.[field];
    if (keep[field] && text !== undefined) {
      picked[field] = text;
    }
  }
  return picked;
}
