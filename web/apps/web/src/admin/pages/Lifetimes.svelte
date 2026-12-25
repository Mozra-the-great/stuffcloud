<script lang="ts">
  import { Input, Select } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { DAYS, LIFETIMES, lifetimes, lifetimeText, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={lifetimes} resetWhat="admin.lifetimes.reset">
  {#snippet fields(
    draft: { default_lifetime: string; max_days: string; grace_days: string },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    <Select
      label={t('admin.lifetimes.first')}
      hint={t('admin.lifetimes.firstHint')}
      name="default_lifetime"
      options={LIFETIMES.map((lifetime) => ({ value: lifetime, label: lifetimeText(lifetime) }))}
      error={errors['default_lifetime']?.() ?? ''}
      onchange={() => {
        edited('default_lifetime');
      }}
      bind:value={draft.default_lifetime}
    />
    <Input
      keepHint
      label={t('admin.lifetimes.latest')}
      hint={t('admin.lifetimes.latestHint', DAYS.max_days)}
      name="max_days"
      inputmode="numeric"
      autocomplete="off"
      error={errors['max_days']?.() ?? ''}
      oninput={() => {
        edited('max_days');
      }}
      bind:value={draft.max_days}
    />
    <Input
      keepHint
      label={t('admin.lifetimes.grace')}
      hint={t('admin.lifetimes.graceHint', DAYS.grace_days)}
      name="grace_days"
      inputmode="numeric"
      autocomplete="off"
      error={errors['grace_days']?.() ?? ''}
      oninput={() => {
        edited('grace_days');
      }}
      bind:value={draft.grace_days}
    />
  {/snippet}
</SettingsForm>
