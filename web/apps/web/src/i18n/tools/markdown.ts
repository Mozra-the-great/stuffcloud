import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the markdown tool: the source of the keys. */
export const en = {
  'markdown.input': 'Markdown',
  'markdown.preview': 'Preview',
  'markdown.tooLong': 'The text is longer than {max} characters.',
  'markdown.timeout': 'Stopped after {seconds} seconds: this text is too complex to render here.',
  'markdown.failed': 'The text could not be rendered.',
  'markdown.rendered': 'Rendered.',
  'markdown.renderedBlocked': {
    one: 'Rendered. {count} picture from the internet was not loaded.',
    other: 'Rendered. {count} pictures from the internet were not loaded.',
  },
  'markdown.blockedImage': '[Picture not loaded: {alt}]',
  'markdown.blockedImageNoAlt': '[Picture not loaded]',
  'markdown.taskDone': 'done',
  'markdown.taskOpen': 'not done',
  'markdown.copyHtml': 'Copy as HTML',
  'markdown.copiedHtml': 'the HTML',
  'markdown.note':
    'The preview shows only what is safe: scripts, frames, forms, styles and event handlers are removed, links need http, https or mailto, and pictures from the internet are replaced by their description, so previewing never contacts a server. Pictures that are part of the text (data: addresses) are shown. The copied HTML has the pictures’ addresses in it.',
  'markdown.sample':
    '# Release notes\n\nA short text with **bold**, *italic*, ~~strikethrough~~ and `code`.\n\n## Checklist\n\n- [x] Write the text\n- [ ] Read it again\n\n## Table\n\n| Tool | Where it runs |\n|:-----|:--------------|\n| Markdown preview | In your browser |\n\n> A quote.\n\n```\nlet total = 1 + 2;\n```\n\nMore at [the project](https://example.org/project).\n\n![A picture from the internet](https://example.org/picture.png)\n',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'markdown.input': 'Markdown',
  'markdown.preview': 'Vorschau',
  'markdown.tooLong': 'Der Text ist länger als {max} Zeichen.',
  'markdown.timeout':
    'Nach {seconds} Sekunden abgebrochen: Dieser Text ist zu komplex, um ihn hier darzustellen.',
  'markdown.failed': 'Der Text konnte nicht dargestellt werden.',
  'markdown.rendered': 'Gerendert.',
  'markdown.renderedBlocked': {
    one: 'Gerendert. {count} Bild aus dem Internet wurde nicht geladen.',
    other: 'Gerendert. {count} Bilder aus dem Internet wurden nicht geladen.',
  },
  'markdown.blockedImage': '[Bild nicht geladen: {alt}]',
  'markdown.blockedImageNoAlt': '[Bild nicht geladen]',
  'markdown.taskDone': 'erledigt',
  'markdown.taskOpen': 'nicht erledigt',
  'markdown.copyHtml': 'Als HTML kopieren',
  'markdown.copiedHtml': 'das HTML',
  'markdown.note':
    'Die Vorschau zeigt nur, was sicher ist: Skripte, Frames, Formulare, Stile und Event-Handler werden entfernt, Links brauchen http, https oder mailto, und Bilder aus dem Internet werden durch ihre Beschreibung ersetzt, damit die Vorschau nie einen Server kontaktiert. Bilder, die Teil des Texts sind (data:-Adressen), werden gezeigt. Im kopierten HTML stehen die Adressen der Bilder.',
  'markdown.sample':
    '# Versionshinweise\n\nEin kurzer Text mit **fett**, *kursiv*, ~~durchgestrichen~~ und `Code`.\n\n## Checkliste\n\n- [x] Text schreiben\n- [ ] Noch einmal lesen\n\n## Tabelle\n\n| Werkzeug | Wo es läuft |\n|:---------|:------------|\n| Markdown-Vorschau | In deinem Browser |\n\n> Ein Zitat.\n\n```\nlet total = 1 + 2;\n```\n\nMehr beim [Projekt](https://example.org/project).\n\n![Ein Bild aus dem Internet](https://example.org/picture.png)\n',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
