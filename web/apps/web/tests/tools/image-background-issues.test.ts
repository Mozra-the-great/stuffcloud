import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { cutIssueText } from '../../src/tools/image-background/issues.ts';
import type { CutIssue } from '../../src/tools/image-background/types.ts';

const ALL: readonly CutIssue[] = [
  'unsupported',
  'too-large',
  'too-many-pixels',
  'out-of-memory',
  'format-unsupported',
  'model-unavailable',
  'failed',
];

afterEach(() => {
  i18n.setLocale('en');
});

describe('cutIssueText', () => {
  it.each(['en', 'de'] as const)('has a sentence for every issue, without a gap (%s)', (locale) => {
    i18n.setLocale(locale);
    for (const issue of ALL) {
      const text = cutIssueText(issue, 'cat.png');
      expect(text, issue).not.toBe('');
      expect(text, issue).not.toMatch(/\{|\}|bg\./);
    }
  });

  it('says what each issue is about, with the name and the limits (English)', () => {
    i18n.setLocale('en');
    expect(cutIssueText('unsupported', 'a.png')).toBe(
      'a.png is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
    );
    expect(cutIssueText('too-large', 'a.png')).toBe('a.png is larger than 128MB.');
    expect(cutIssueText('too-many-pixels', 'a.png')).toBe(
      'a.png has too many pixels: at most 50 megapixels and 16,384 pixels on a side.',
    );
    expect(cutIssueText('out-of-memory', 'a.png')).toBe(
      'The browser ran out of memory while working on a.png. Close other tabs or use a smaller picture.',
    );
    expect(cutIssueText('model-unavailable', 'a.png')).toBe(
      'The model could not be loaded. Check your connection and try again. Your picture was not uploaded.',
    );
    expect(cutIssueText('failed', 'a.png')).toBe(
      'Your browser could not read or cut a.png. Try another picture. Nothing was uploaded.',
    );
  });

  it('tells a format the browser cannot save the same as any other failure of the browser', () => {
    i18n.setLocale('en');
    expect(cutIssueText('format-unsupported', 'a.png')).toBe(cutIssueText('failed', 'a.png'));
  });

  it('gives each issue that has its own advice its own sentence', () => {
    i18n.setLocale('en');
    const sentences = new Set(
      ALL.filter((issue) => issue !== 'format-unsupported').map((issue) =>
        cutIssueText(issue, 'a.png'),
      ),
    );
    expect(sentences.size).toBe(ALL.length - 1);
  });
});
