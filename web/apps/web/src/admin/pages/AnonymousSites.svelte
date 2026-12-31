<script lang="ts">
  import { Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import {
    ANONYMOUS_LIMITS,
    anonymousSites,
    type AnonymousField,
    type FieldErrors,
  } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();
</script>

<SettingsForm {...props} group={anonymousSites} resetWhat="admin.anonymous.reset">
  {#snippet fields(
    draft: Record<AnonymousField['name'], string>,
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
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
  {/snippet}
</SettingsForm>
