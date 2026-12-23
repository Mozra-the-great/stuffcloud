<script lang="ts">
  import { Select } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { appearance, SEASONS, seasonText, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={appearance} resetWhat="admin.season.reset">
  {#snippet fields(draft: { season: string }, errors: FieldErrors, edited: (name: string) => void)}
    <Select
      label={t('admin.season.choice')}
      hint={t('admin.season.hint')}
      name="season"
      options={SEASONS.map((season) => ({ value: season, label: seasonText(season) }))}
      error={errors['season']?.() ?? ''}
      onchange={() => {
        edited('season');
      }}
      bind:value={draft.season}
    />
  {/snippet}
</SettingsForm>
