<script lang="ts">
  import { Input, RadioGroup } from '@mozra-the-great/kern';
  import { SECOND_FACTOR_PATH } from '../../account/paths.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { MAX_FACTOR_DAYS, requiredFactor, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  /** Whom the server asks for a second factor (#514, ADR 0077), and how long they have for it (#566, ADR 0080). */
  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={requiredFactor} resetWhat="admin.factor.reset">
  {#snippet fields(
    draft: { required_for: string; deadline_days: string },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    <p>{t('admin.factor.what')}</p>
    <p>{t('admin.factor.provider')}</p>
    <p>
      {t('admin.factor.own')}
      <a href={SECOND_FACTOR_PATH}>{t('admin.factor.toOwn')}</a>
    </p>
    <RadioGroup
      label={t('admin.factor.who')}
      name="required_for"
      options={[
        {
          value: 'nobody',
          label: t('admin.factor.nobody'),
          hint: t('admin.factor.nobodyHint'),
        },
        {
          value: 'administrators',
          label: t('admin.factor.admins'),
          hint: t('admin.factor.adminsHint'),
        },
        {
          value: 'everybody',
          label: t('admin.factor.everybody'),
          hint: t('admin.factor.everybodyHint'),
        },
      ]}
      error={errors['required_for']?.() ?? ''}
      onchange={() => {
        edited('required_for');
      }}
      bind:value={draft.required_for}
    />
    <Input
      keepHint
      label={t('admin.factor.days')}
      hint={t('admin.factor.daysHint', { max: MAX_FACTOR_DAYS })}
      name="deadline_days"
      inputmode="numeric"
      autocomplete="off"
      error={errors['deadline_days']?.() ?? ''}
      oninput={() => {
        edited('deadline_days');
      }}
      bind:value={draft.deadline_days}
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
