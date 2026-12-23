<script lang="ts">
  import { Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { tokenLimits, MAX_TOKEN_DAYS, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={tokenLimits} resetWhat="admin.tokens.reset">
  {#snippet fields(
    draft: { admin_max_days: string },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    <Input
      keepHint
      label={t('admin.tokens.days')}
      hint={t('admin.tokens.hint', { max: MAX_TOKEN_DAYS })}
      name="admin_max_days"
      inputmode="numeric"
      autocomplete="off"
      error={errors['admin_max_days']?.() ?? ''}
      oninput={() => {
        edited('admin_max_days');
      }}
      bind:value={draft.admin_max_days}
    />
  {/snippet}
</SettingsForm>
