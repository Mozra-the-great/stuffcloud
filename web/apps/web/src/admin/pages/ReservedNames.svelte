<script lang="ts">
  import { Textarea } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { reservedNames, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={reservedNames} resetWhat="admin.names.reset">
  {#snippet fields(draft: { names: string }, errors: FieldErrors, edited: (name: string) => void)}
    <Textarea
      keepHint
      label={t('admin.names.list')}
      hint={t('admin.names.hint')}
      name="names"
      rows={8}
      spellcheck={false}
      autocapitalize="off"
      error={errors['names']?.() ?? ''}
      oninput={() => {
        edited('names');
      }}
      bind:value={draft.names}
    />
  {/snippet}
</SettingsForm>
