import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { pixelIssueText } from '../../src/tools/image-pixelate/issues.ts';
import type { PixelIssue } from '../../src/tools/image-pixelate/types.ts';

const ALL: readonly PixelIssue[] = [
  'unsupported',
  'too-large',
  'too-many-pixels',
  'output-too-large',
  'out-of-memory',
  'format-unsupported',
  'failed',
];

afterEach(() => {
  i18n.setLocale('en');
});

describe('pixelIssueText', () => {
  it.each(['en', 'de'] as const)('has a sentence for every issue, without a gap (%s)', (locale) => {
    i18n.setLocale(locale);
    for (const issue of ALL) {
      const text = pixelIssueText(issue, 'cat.png');
      expect(text, issue).not.toBe('');
      expect(text, issue).not.toMatch(/\{|\}|pixel\./);
    }
  });

  it('says what each issue is about, with the name and the limits (English)', () => {
    i18n.setLocale('en');
    expect(pixelIssueText('unsupported', 'a.png')).toBe(
      'a.png is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
    );
    expect(pixelIssueText('too-large', 'a.png')).toBe('a.png is larger than 128MB.');
    expect(pixelIssueText('too-many-pixels', 'a.png')).toBe(
      'a.png has too many pixels: at most 50 megapixels and 16,384 pixels on a side.',
    );
    expect(pixelIssueText('output-too-large', 'a.png')).toBe(
      'The PNG for a.png would have more than 50 megapixels or more than 16,384 pixels on a side. Choose a smaller size.',
    );
    expect(pixelIssueText('out-of-memory', 'a.png')).toBe(
      'The browser ran out of memory while working on a.png. Close other tabs or use a smaller picture.',
    );
    expect(pixelIssueText('failed', 'a.png')).toBe(
      'Your browser could not read or save a.png. Try another picture. Nothing was uploaded.',
    );
  });

  it('tells a format the browser cannot save the same as any other failure of the browser', () => {
    i18n.setLocale('en');
    expect(pixelIssueText('format-unsupported', 'a.png')).toBe(pixelIssueText('failed', 'a.png'));
  });

  it('gives each issue that has its own advice its own sentence', () => {
    i18n.setLocale('en');
    const sentences = new Set(
      ALL.filter((issue) => issue !== 'format-unsupported').map((issue) =>
        pixelIssueText(issue, 'a.png'),
      ),
    );
    expect(sentences.size).toBe(ALL.length - 1);
  });
});
