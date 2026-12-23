<script lang="ts">
  import { RadioGroup } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { signup, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={signup} resetWhat="admin.signup.reset">
  {#snippet fields(draft: { mode: string }, errors: FieldErrors, edited: (name: string) => void)}
    <RadioGroup
      label={t('admin.signup.mode')}
      name="mode"
      options={[
        {
          value: 'invite-only',
          label: t('admin.signup.invite'),
          hint: t('admin.signup.inviteHint'),
        },
        { value: 'open', label: t('admin.signup.open'), hint: t('admin.signup.openHint') },
        { value: 'oidc-only', label: t('admin.signup.oidc'), hint: t('admin.signup.oidcHint') },
      ]}
      error={errors['mode']?.() ?? ''}
      onchange={() => {
        edited('mode');
      }}
      bind:value={draft.mode}
    />
  {/snippet}
</SettingsForm>
