<script lang="ts">
  import { Checkbox, Input } from '@mozra-the-great/kern';
  import { ADMIN_PATH } from '../../account/paths.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { MAX_ACCESS_DAYS, providerOnly, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  /** How long an account that signs in through the provider only can be used after it did (#526, ADR 0081). */
  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={providerOnly} resetWhat="admin.provider.reset">
  {#snippet fields(
    draft: { access_days: string; new_accounts: boolean },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    <p>{t('admin.provider.what')}</p>
    <p><a href="{ADMIN_PATH}/users">{t('admin.provider.toPeople')}</a></p>
    <p>{t('admin.provider.service')}</p>
    <Input
      keepHint
      label={t('admin.provider.days')}
      hint={t('admin.provider.daysHint', { max: MAX_ACCESS_DAYS })}
      name="access_days"
      inputmode="numeric"
      autocomplete="off"
      error={errors['access_days']?.() ?? ''}
      oninput={() => {
        edited('access_days');
      }}
      bind:value={draft.access_days}
    />
    <Checkbox
      label={t('admin.provider.fresh')}
      hint={t('admin.provider.freshHint')}
      name="new_accounts"
      onchange={() => {
        edited('new_accounts');
      }}
      bind:checked={draft.new_accounts}
    />
  {/snippet}
</SettingsForm>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  a {
    text-decoration: underline;
    text-underline-offset: var(--k-space-1);
  }
</style>
