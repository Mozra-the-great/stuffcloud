<script lang="ts">
  import { Input, Switch } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/admin.ts';
  import { TEXT_SIZES, texts, type FieldErrors } from '../groups.ts';
  import type { AdminPageProps } from '../pages.ts';
  import SettingsForm from '../SettingsForm.svelte';

  let props: AdminPageProps = $props();

  const SIZES = [
    { name: 'max_files', label: 'admin.texts.files', hint: 'admin.texts.filesHint' },
    { name: 'file_kilobytes', label: 'admin.texts.fileSize', hint: 'admin.texts.fileSizeHint' },
    { name: 'text_kilobytes', label: 'admin.texts.textSize', hint: 'admin.texts.textSizeHint' },
  ] as const;
</script>

<SettingsForm {...props} group={texts} resetWhat="admin.texts.reset">
  {#snippet fields(
    draft: {
      max_files: string;
      file_kilobytes: string;
      text_kilobytes: string;
      pictures: boolean;
    },
    errors: FieldErrors,
    edited: (name: string) => void,
  )}
    {#each SIZES as { name, label, hint } (name)}
      <Input
        keepHint
        label={t(label)}
        hint={t(hint, { max: TEXT_SIZES[name] })}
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
    <Switch
      label={t('admin.texts.pictures')}
      hint={t('admin.texts.picturesHint')}
      name="pictures"
      onchange={() => {
        edited('pictures');
      }}
      bind:checked={draft.pictures}
    />
  {/snippet}
</SettingsForm>
