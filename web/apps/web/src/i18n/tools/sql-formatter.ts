import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the sql-formatter tool: the source of the keys. */
export const en = {
  'sql.input': 'SQL',
  'sql.result': 'Formatted SQL',
  'sql.dialect': 'Dialect',
  'sql.dialect.standard': 'Standard SQL',
  'sql.dialect.postgresql': 'PostgreSQL',
  'sql.dialect.mysql': 'MySQL and MariaDB',
  'sql.dialect.sqlite': 'SQLite',
  'sql.dialect.sqlserver': 'SQL Server (T-SQL)',
  'sql.dialect.oracle': 'Oracle (PL/SQL)',
  'sql.dialectHint':
    'The dialect decides how quotes, comments and parameters are read. The layout is the same.',
  'sql.case': 'Keywords',
  'sql.case.upper': 'UPPER CASE',
  'sql.case.lower': 'lower case',
  'sql.case.preserve': 'As written',
  'sql.indent': 'Layout',
  'sql.indent.2': '2 spaces',
  'sql.indent.4': '4 spaces',
  'sql.indent.tab': 'Tab',
  'sql.indent.min': 'One line',
  'sql.tooLong': 'The text is longer than {max} characters.',
  'sql.done': 'Formatted: {lines} lines.',
  'sql.empty': 'Nothing to format yet.',
  'sql.copy': 'Copy result',
  'sql.copied': 'the SQL',
  'sql.download': 'Download result',
  'sql.useAsInput': 'Use the result as the input',
  'sql.note':
    'Only white space and the case of keywords change; every other character stays. The formatter does not check that the SQL is valid, and it never runs it.',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'sql.input': 'SQL',
  'sql.result': 'Formatiertes SQL',
  'sql.dialect': 'Dialekt',
  'sql.dialect.standard': 'Standard-SQL',
  'sql.dialect.postgresql': 'PostgreSQL',
  'sql.dialect.mysql': 'MySQL und MariaDB',
  'sql.dialect.sqlite': 'SQLite',
  'sql.dialect.sqlserver': 'SQL Server (T-SQL)',
  'sql.dialect.oracle': 'Oracle (PL/SQL)',
  'sql.dialectHint':
    'Der Dialekt bestimmt, wie Anführungszeichen, Kommentare und Parameter gelesen werden. Die Darstellung ist dieselbe.',
  'sql.case': 'Schlüsselwörter',
  'sql.case.upper': 'GROSSBUCHSTABEN',
  'sql.case.lower': 'kleinbuchstaben',
  'sql.case.preserve': 'Wie geschrieben',
  'sql.indent': 'Darstellung',
  'sql.indent.2': '2 Leerzeichen',
  'sql.indent.4': '4 Leerzeichen',
  'sql.indent.tab': 'Tabulator',
  'sql.indent.min': 'Eine Zeile',
  'sql.tooLong': 'Der Text ist länger als {max} Zeichen.',
  'sql.done': 'Formatiert: {lines} Zeilen.',
  'sql.empty': 'Noch nichts zu formatieren.',
  'sql.copy': 'Ergebnis kopieren',
  'sql.copied': 'das SQL',
  'sql.download': 'Ergebnis herunterladen',
  'sql.useAsInput': 'Ergebnis als Eingabe verwenden',
  'sql.note':
    'Nur Leerraum und die Schreibweise der Schlüsselwörter ändern sich; jedes andere Zeichen bleibt. Der Formatierer prüft nicht, ob das SQL gültig ist, und führt es nie aus.',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
