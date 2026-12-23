<script lang="ts">
  import { StatusMessage, Switch } from '@mozra-the-great/kern';
  import { getTools } from '../../app/context.ts';
  import { LEFT_OUT } from '../../app/tool-entries.ts';
  import { switchOff } from '../../app/tool-switches.ts';
  import { CATEGORY_LABELS, toolsInCategory, usedCategories } from '../../app/tools.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import type { FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';
  import { toolSwitches, type Switches } from '../tools.ts';

  /** Which tools the server offers (ADR 0038): a switch for each tool of the build. */
  let props: AdminPageProps = $props();

  const tools = getTools();
  const { every } = tools;
  const group = toolSwitches(every, LEFT_OUT);
</script>

<!-- This app follows what is on the server at once; the visitors do when they load the page again. -->
<SettingsForm
  {...props}
  {group}
  resetWhat="admin.tools.reset"
  onversion={(value: { readonly disabled: readonly string[] } | undefined) => {
    switchOff(tools, value?.disabled ?? []);
  }}
>
  {#snippet fields(draft: Switches, errors: FieldErrors, edited: (name: string) => void)}
    <p>{t('admin.tools.hint')}</p>
    {#each usedCategories(every) as category (category)}
      <fieldset>
        <legend>{t(CATEGORY_LABELS[category])}</legend>
        {#each toolsInCategory(every, category) as tool (tool.id)}
          <Switch
            label={tool.name[i18n.locale]}
            name={tool.id}
            onchange={() => {
              edited('disabled');
            }}
            bind:checked={draft[tool.id]}
          />
        {/each}
      </fieldset>
    {/each}
    <StatusMessage kind="alert" message={errors['disabled']?.() ?? ''} />
  {/snippet}
</SettingsForm>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: var(--k-space-2);
    padding: 0;
    font-weight: 500;
  }
</style>
