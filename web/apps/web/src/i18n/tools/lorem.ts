import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the lorem tool: the source of the keys. */
export const en = {
  'lorem.unit': 'Unit',
  'lorem.unit.words': 'Words',
  'lorem.unit.sentences': 'Sentences',
  'lorem.unit.paragraphs': 'Paragraphs',
  'lorem.count': 'Amount',
  'lorem.countHint': 'From 1 to {max}.',
  'lorem.countError': 'Enter a whole number from 1 to {max}.',
  'lorem.classic': 'Start with “Lorem ipsum dolor sit amet”',
  'lorem.generate': 'Generate new text',
  'lorem.announce': 'New text ready.',
  'lorem.result': 'Your text',
  'lorem.text': 'Placeholder text',
  'lorem.copy': 'Copy text',
  'lorem.copiedValue': 'the text',
  'lorem.download': 'Download as .txt',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'lorem.unit': 'Einheit',
  'lorem.unit.words': 'Wörter',
  'lorem.unit.sentences': 'Sätze',
  'lorem.unit.paragraphs': 'Absätze',
  'lorem.count': 'Menge',
  'lorem.countHint': 'Von 1 bis {max}.',
  'lorem.countError': 'Gib eine ganze Zahl von 1 bis {max} ein.',
  'lorem.classic': 'Mit „Lorem ipsum dolor sit amet“ beginnen',
  'lorem.generate': 'Neuen Text erzeugen',
  'lorem.announce': 'Neuer Text fertig.',
  'lorem.result': 'Dein Text',
  'lorem.text': 'Platzhaltertext',
  'lorem.copy': 'Text kopieren',
  'lorem.copiedValue': 'der Text',
  'lorem.download': 'Als .txt herunterladen',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
