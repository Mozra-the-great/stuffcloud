<script lang="ts">
  import { Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { MAX_SITES, quotas, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={quotas} resetWhat="admin.quotas.reset">
  {#snippet fields(
    draft: { sites_per_account: string },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    <Input
      keepHint
      label={t('admin.quotas.sites')}
      hint={t('admin.quotas.hint', { max: MAX_SITES })}
      name="sites_per_account"
      inputmode="numeric"
      autocomplete="off"
      error={errors['sites_per_account']?.() ?? ''}
      oninput={() => {
        edited('sites_per_account');
      }}
      bind:value={draft.sites_per_account}
    />
  {/snippet}
</SettingsForm>
