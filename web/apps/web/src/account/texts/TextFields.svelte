<script lang="ts">
  import { Button, Input, Textarea } from '@mozra-the-great/kern';
  import { t } from '../../i18n/pages/texts.ts';
  import type { TextDraft } from './draft.svelte.ts';

  /** The fields of a text, for the form of whoever may write it: with an edit link (#51), or with the key of a site (#54). */
  interface Props {
    draft: TextDraft;
    /** Something was changed: what the page said about the last attempt is out of date. */
    onedit: () => void;
  }

  let { draft, onedit }: Props = $props();

  let adder: HTMLElement | undefined = $state();

  function edited(field: string): void {
    onedit();
    draft.edited(field);
  }

  async function remove(index: number): Promise<void> {
    onedit();
    await draft.remove(index);
    adder?.querySelector('button')?.focus();
  }
</script>

<Input
  label={t('edit.name')}
  hint={t('edit.nameHint')}
  name="title"
  autocomplete="off"
  error={draft.errorOf('title')}
  oninput={() => {
    edited('title');
  }}
  bind:value={draft.title}
/>
{#each draft.files as file, index (file)}
  {@const field = `files/${String(index)}`}
  <fieldset>
    <legend>{t('edit.file', { number: index + 1 })}</legend>
    <Input
      label={t('edit.fileName')}
      hint={t('edit.fileNameHint')}
      name={`${field}/name`}
      autocomplete="off"
      autocapitalize="none"
      spellcheck={false}
      error={draft.errorOf(`${field}/name`)}
      oninput={() => {
        edited(`${field}/name`);
      }}
      bind:value={file.name}
    />
    <Input
      label={t('edit.language')}
      hint={t('edit.languageHint')}
      name={`${field}/language`}
      autocomplete="off"
      autocapitalize="none"
      spellcheck={false}
      error={draft.errorOf(`${field}/language`)}
      oninput={() => {
        edited(`${field}/language`);
      }}
      bind:value={file.language}
    />
    <Textarea
      label={t('edit.content')}
      name={`${field}/content`}
      rows={12}
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      error={draft.errorOf(`${field}/content`)}
      oninput={() => {
        edited(`${field}/content`);
      }}
      bind:value={file.content}
    />
    {#if draft.files.length > 1}
      <div>
        <Button variant="secondary" size="sm" onclick={() => void remove(index)}>
          {t('edit.remove', { number: index + 1 })}
        </Button>
      </div>
    {/if}
  </fieldset>
{/each}
<div bind:this={adder}>
  <Button
    variant="secondary"
    onclick={() => {
      onedit();
      void draft.add();
    }}
  >
    {t('edit.add')}
  </Button>
</div>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    min-width: 0;
    margin: 0;
    padding: var(--k-space-4);
    border: var(--k-border-w) solid var(--k-border);
    border-radius: var(--k-radius-field);
  }

  legend {
    padding: 0 var(--k-space-2);
    font-weight: 500;
  }
</style>
