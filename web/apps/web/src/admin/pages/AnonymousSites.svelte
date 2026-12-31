<script lang="ts">
  import { Input, Textarea } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import {
    ANONYMOUS_LIMITS,
    anonymousSites,
    type AnonymousDraft,
    type FieldErrors,
  } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={anonymousSites} resetWhat="admin.anonymous.reset">
  {#snippet fields(draft: AnonymousDraft, errors: FieldErrors, edited: (name: string) => void)}
    {#each ANONYMOUS_LIMITS as { name, label, hint, max } (name)}
      <Input
        keepHint
        label={t(label)}
        hint={t(hint, { max })}
        {name}
        inputmode="numeric"
        autocomplete="off"
        error={errors[name]?.() ?? ''}
        oninput={() => {
          edited(name);
        }}
        bind:value={draft[name]}
      />
    {/each}
    <Textarea
      keepHint
      label={t('admin.anonymous.networks')}
      hint={t('admin.anonymous.networksHint')}
      name="networks"
      rows={4}
      spellcheck={false}
      autocapitalize="off"
      error={errors['networks']?.() ?? ''}
      oninput={() => {
        edited('networks');
      }}
      bind:value={draft.networks}
    />
  {/snippet}
</SettingsForm>
