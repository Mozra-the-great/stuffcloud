<script lang="ts">
  import { Input } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { ARCHIVE_BOUNDS, archives, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();

  const NUMBERS = [
    { name: 'ratio', label: 'admin.archives.ratio', hint: 'admin.archives.ratioHint' },
    { name: 'at_once', label: 'admin.archives.atOnce', hint: 'admin.archives.atOnceHint' },
    {
      name: 'at_once_per_account',
      label: 'admin.archives.ownAtOnce',
      hint: 'admin.archives.ownAtOnceHint',
    },
  ] as const;
</script>

<SettingsForm {...props} group={archives} resetWhat="admin.archives.reset">
  {#snippet fields(
    draft: { ratio: string; at_once: string; at_once_per_account: string },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    {#each NUMBERS as { name, label, hint } (name)}
      <Input
        keepHint
        label={t(label)}
        hint={t(hint, ARCHIVE_BOUNDS[name])}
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
