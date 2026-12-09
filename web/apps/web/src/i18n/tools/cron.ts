import { defineMessages, type ScopeKey } from '../scope.ts';
import type { Message } from '../types.ts';

/** English texts of the cron tool: the source of the keys. */
export const en = {
  'cron.expression': 'CRON expression',
  'cron.expressionHint':
    'Five fields (minute hour day month weekday), six with seconds first, seven with a year last, or a name such as @daily.',
  'cron.timeZone': 'Time zone',
  'cron.timeZoneError': 'Choose a time zone from the list.',
  'cron.timeZoneNone': 'No time zone matches',
  'cron.timeZoneToggle': 'Show time zones',
  'cron.count': 'Number of runs',
  'cron.countHint': 'From 1 to 50',
  'cron.countError': 'Enter a whole number from 1 to 50.',
  'cron.explanation': 'In plain language',
  'cron.copy': 'Copy explanation',
  'cron.equivalent': 'Written out: {expression}',
  'cron.runs': 'Next runs',
  'cron.runs.caption': 'The next runs of the schedule',
  'cron.runs.number': 'No.',
  'cron.runs.local': 'Time in {zone}',
  'cron.runs.utc': 'UTC',
  'cron.runs.none': 'This schedule never runs again.',
  'cron.runs.fewer': {
    one: 'Only {count} run is left; the schedule ends after it.',
    other: 'Only {count} runs are left; the schedule ends after them.',
  },
  'cron.note.dayOr':
    'Day of month and day of week are both set, so cron runs on every day that matches either of them.',
  'cron.note.dayAnd':
    'One of the two day fields starts with *, so a day has to match both of them.',
  'cron.note.numbers':
    'Weekday numbers follow Unix cron: 0 and 7 are Sunday, 1 is Monday. Quartz counts Sunday as 1; use names (MON, TUE) there.',
  'cron.note.dst':
    'Clock changes: a time the clock skips is not run. A time that happens twice runs once, unless the schedule runs in every hour.',
  'cron.announce.runs': '{explanation}. Next run: {next}.',
  'cron.error.empty': 'Enter a CRON expression.',
  'cron.error.tooLong': 'This text is too long for a CRON expression (at most {max} characters).',
  'cron.error.fieldCount':
    'A CRON expression has 5, 6 or 7 fields separated by spaces; this one has {count}.',
  'cron.error.unknownMacro':
    '"{token}" is not a known name. Use @yearly, @annually, @monthly, @weekly, @daily, @midnight or @hourly.',
  'cron.error.reboot': '@reboot runs once at start-up, so it has no run times.',
  'cron.error.emptyItem': '{field}: a part is empty (look for a double or a trailing comma).',
  'cron.error.syntax': '{field}: "{token}" is not a value, a range or a step.',
  'cron.error.outOfRange': '{field}: "{token}" is outside {min} to {max}.',
  'cron.error.rangeOrder':
    '{field}: "{token}" starts after it ends. Ranges do not wrap around; write two ranges.',
  'cron.error.stepZero': '{field}: the step of "{token}" must be at least 1.',
  'cron.error.stepTooLarge': '{field}: the step of "{token}" is larger than the field ({max}).',
  'cron.error.unsupportedSpecial':
    '{field}: "{token}" only works with six or seven fields (the Quartz form).',
  'cron.error.badNth': '{field}: in "{token}" the number after # must be 1 to 5.',
  'cron.field.second': 'Second',
  'cron.field.minute': 'Minute',
  'cron.field.hour': 'Hour',
  'cron.field.dayOfMonth': 'Day of month',
  'cron.field.month': 'Month',
  'cron.field.dayOfWeek': 'Day of week',
  'cron.field.year': 'Year',
} as const satisfies Readonly<Record<string, Message>>;

/** German texts: exactly the keys of `en` (a missing or an extra key does not compile). */
export const de: Readonly<Record<keyof typeof en, Message>> = {
  'cron.expression': 'CRON-Ausdruck',
  'cron.expressionHint':
    'Fünf Felder (Minute Stunde Tag Monat Wochentag), sechs mit Sekunden vorn, sieben mit Jahr hinten oder ein Name wie @daily.',
  'cron.timeZone': 'Zeitzone',
  'cron.timeZoneError': 'Wähle eine Zeitzone aus der Liste.',
  'cron.timeZoneNone': 'Keine Zeitzone gefunden',
  'cron.timeZoneToggle': 'Zeitzonen anzeigen',
  'cron.count': 'Anzahl der Ausführungen',
  'cron.countHint': 'Von 1 bis 50',
  'cron.countError': 'Gib eine ganze Zahl von 1 bis 50 ein.',
  'cron.explanation': 'In Klartext',
  'cron.copy': 'Erklärung kopieren',
  'cron.equivalent': 'Ausgeschrieben: {expression}',
  'cron.runs': 'Nächste Ausführungen',
  'cron.runs.caption': 'Die nächsten Ausführungen des Zeitplans',
  'cron.runs.number': 'Nr.',
  'cron.runs.local': 'Zeit in {zone}',
  'cron.runs.utc': 'UTC',
  'cron.runs.none': 'Dieser Zeitplan läuft nie wieder.',
  'cron.runs.fewer': {
    one: 'Es bleibt nur {count} Ausführung; danach endet der Zeitplan.',
    other: 'Es bleiben nur {count} Ausführungen; danach endet der Zeitplan.',
  },
  'cron.note.dayOr':
    'Tag des Monats und Wochentag sind beide gesetzt, daher läuft cron an jedem Tag, auf den eines von beiden passt.',
  'cron.note.dayAnd':
    'Eines der beiden Tagesfelder beginnt mit *, daher muss ein Tag auf beide passen.',
  'cron.note.numbers':
    'Wochentagszahlen folgen dem Unix-cron: 0 und 7 sind Sonntag, 1 ist Montag. Quartz zählt den Sonntag als 1; nimm dort Namen (MON, TUE).',
  'cron.note.dst':
    'Zeitumstellung: Eine Zeit, die die Uhr überspringt, läuft nicht. Eine Zeit, die doppelt vorkommt, läuft einmal, außer der Zeitplan läuft in jeder Stunde.',
  'cron.announce.runs': '{explanation}. Nächste Ausführung: {next}.',
  'cron.error.empty': 'Gib einen CRON-Ausdruck ein.',
  'cron.error.tooLong':
    'Dieser Text ist zu lang für einen CRON-Ausdruck (höchstens {max} Zeichen).',
  'cron.error.fieldCount':
    'Ein CRON-Ausdruck hat 5, 6 oder 7 Felder, getrennt durch Leerzeichen; dieser hat {count}.',
  'cron.error.unknownMacro':
    '„{token}“ ist kein bekannter Name. Nimm @yearly, @annually, @monthly, @weekly, @daily, @midnight oder @hourly.',
  'cron.error.reboot': '@reboot läuft einmal beim Start und hat daher keine Ausführungszeiten.',
  'cron.error.emptyItem':
    '{field}: Ein Teil ist leer (prüfe auf ein doppeltes oder abschließendes Komma).',
  'cron.error.syntax': '{field}: „{token}“ ist kein Wert, kein Bereich und kein Schritt.',
  'cron.error.outOfRange': '{field}: „{token}“ liegt außerhalb von {min} bis {max}.',
  'cron.error.rangeOrder':
    '{field}: „{token}“ beginnt nach seinem Ende. Bereiche laufen nicht über das Ende hinaus; schreibe zwei Bereiche.',
  'cron.error.stepZero': '{field}: Der Schritt von „{token}“ muss mindestens 1 sein.',
  'cron.error.stepTooLarge': '{field}: Der Schritt von „{token}“ ist größer als das Feld ({max}).',
  'cron.error.unsupportedSpecial':
    '{field}: „{token}“ gibt es nur mit sechs oder sieben Feldern (die Quartz-Form).',
  'cron.error.badNth': '{field}: In „{token}“ muss die Zahl nach # von 1 bis 5 gehen.',
  'cron.field.second': 'Sekunde',
  'cron.field.minute': 'Minute',
  'cron.field.hour': 'Stunde',
  'cron.field.dayOfMonth': 'Tag des Monats',
  'cron.field.month': 'Monat',
  'cron.field.dayOfWeek': 'Wochentag',
  'cron.field.year': 'Jahr',
};

export const messages = defineMessages(en, de);

/** Text for a key of this scope, its bases or the shell, in the current language. */
export const t = messages.t;

export type MessageKey = ScopeKey<typeof messages>;
