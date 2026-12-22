import type { CreditField, Credits, KeepCredits } from '../../images/credits.ts';
import { t, type MessageKey } from '../../i18n/tools/image-convert.ts';

/** The three cases of a sentence about the two fields. */
interface Sentences {
  readonly both: MessageKey;
  readonly author: MessageKey;
  readonly copyright: MessageKey;
}

const KEPT: Sentences = {
  both: 'imgconv.kept.both',
  author: 'imgconv.kept.author',
  copyright: 'imgconv.kept.copyright',
};
const MISSING: Sentences = {
  both: 'imgconv.missing.both',
  author: 'imgconv.missing.author',
  copyright: 'imgconv.missing.copyright',
};

function sentence(keys: Sentences, about: (field: CreditField) => boolean): MessageKey | undefined {
  if (about('author')) {
    return about('copyright') ? keys.both : keys.author;
  }
  return about('copyright') ? keys.copyright : undefined;
}

/** What of the wanted details stands in a result, word for word, and what the original did not have; empty when nothing was wanted. */
export function keptText(keep: KeepCredits, kept: Credits): string {
  const params = { author: kept.author ?? '', copyright: kept.copyright ?? '' };
  return [
    sentence(KEPT, (field) => kept[field] !== undefined),
    sentence(MISSING, (field) => keep[field] && kept[field] === undefined),
  ]
    .flatMap((key) => (key === undefined ? [] : [t(key, params)]))
    .join(' ');
}
