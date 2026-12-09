import { defineMessages } from '../../src/i18n/scope.ts';

/** A scope the way a tool declares it: its own texts, one base, the shell below both. */
export const baseScope = defineMessages(
  {
    'probe.base.hello': 'Hello from the base',
    'probe.base.count': { one: '{count} item', other: '{count} items' },
  },
  {
    'probe.base.hello': 'Hallo aus der Basis',
    'probe.base.count': { one: '{count} Eintrag', other: '{count} Einträge' },
  },
);

export const probeScope = defineMessages(
  { 'probe.greeting': 'Hello {name}', 'probe.only.en': 'Only in English' },
  { 'probe.greeting': 'Hallo {name}', 'probe.only.en': 'Nur auf Deutsch' },
  [baseScope],
);
