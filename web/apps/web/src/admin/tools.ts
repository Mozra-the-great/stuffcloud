import type { components } from '@stuffcloud/api-client';
import type { ToolEntry } from '../app/tools.ts';
import { i18n } from '../i18n/index.ts';
import { t } from '../i18n/pages/admin.ts';
import type { SettingsGroup } from './groups.ts';

type ToolSwitches = components['schemas']['ToolSwitches'];

/** Each tool, and whether it is on. */
export type Switches = Record<string, boolean>;

/**
 * The settings group `tools` (ADR 0038) for the tools of this build. `leftOut` are the ones its
 * `tools.config.json` leaves out: nobody can switch them here, but one that the group names stays in it. An id
 * that this build does not know at all is left out of the next write, because the server refuses it.
 */
export function toolSwitches(
  every: readonly ToolEntry[],
  leftOut: readonly string[],
): SettingsGroup<ToolSwitches, Switches> {
  const ids = [...every.map(({ id }) => id), ...leftOut];
  return {
    api: {
      get: (client) => client.GET('/api/v1/settings/tools'),
      put: (client, body, params) => client.PUT('/api/v1/settings/tools', { body, params }),
      remove: (client, params) => client.DELETE('/api/v1/settings/tools', { params }),
      parse: ({ disabled }) =>
        Array.isArray(disabled)
          ? { disabled: disabled.map(String) as ToolSwitches['disabled'] }
          : undefined,
    },
    defaults: { disabled: [] },
    toDraft: (value) => {
      const off = new Set<string>(value?.disabled);
      return Object.fromEntries(ids.map((id) => [id, !off.has(id)]));
    },
    check: () => ({}),
    toValue: (draft) => ({
      disabled: ids.filter((id) => draft[id] === false) as ToolSwitches['disabled'],
    }),
    describe: (value) => {
      const off = new Set<string>(value?.disabled);
      const names = every.filter(({ id }) => off.has(id)).map(({ name }) => name[i18n.locale]);
      return [
        { label: 'admin.tools.off', text: names.length === 0 ? t('admin.none') : names.join(', ') },
      ];
    },
    invalid: { disabled: () => t('admin.tools.unknown') },
  };
}
