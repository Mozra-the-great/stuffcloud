<script lang="ts">
  import { Button, FileDrop } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import { t } from '../../i18n/pages/upload.ts';
  import { entriesOf, selectionOf, type Selection } from './picked.ts';

  /**
   * Files, a folder or an archive, by a drop or by the dialogs of the browser (#52, #54).
   *
   * `FileDrop` knows no folders, so their part of it is here, waiting for kern#273.
   */
  interface Props {
    disabled: boolean;
    /** What a dialog gave. */
    onselect: (selection: Selection) => void;
    /** What was dropped, and has to be read with `readDrop`. */
    ondropped: (entries: readonly FileSystemEntry[]) => void;
    /** More buttons next to the one for a folder. */
    children?: Snippet;
  }

  let { disabled, onselect, ondropped, children }: Props = $props();

  let folder: HTMLInputElement | undefined = $state();
  /** A drop is being handled whose files come from its entries, which know the folders. Without entries `FileDrop` has the files. */
  let dropping = false;
</script>

<div
  class="pick"
  role="presentation"
  ondropcapture={(event: DragEvent) => {
    const entries = entriesOf(event.dataTransfer?.items ?? []);
    dropping = entries.length > 0;
    if (dropping && !disabled) {
      ondropped(entries);
    }
  }}
  ondrop={() => {
    dropping = false;
  }}
>
  <FileDrop
    mode="dispatch"
    multiple
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('upload.drop')}
    buttonLabel={t('upload.pickFiles')}
    {disabled}
    onfiles={(files) => {
      if (!dropping) {
        onselect(selectionOf(files));
      }
    }}
  />
</div>
<div class="actions">
  <Button variant="secondary" {disabled} onclick={() => folder?.click()}>
    {t('upload.pickFolder')}
  </Button>
  {@render children?.()}
  <input
    bind:this={folder}
    type="file"
    webkitdirectory
    multiple
    hidden
    data-folder
    onchange={(event) => {
      const input = event.currentTarget;
      const files = [...(input.files ?? [])];
      // The same folder can be picked again.
      input.value = '';
      if (files.length > 0) {
        onselect(selectionOf(files));
      }
    }}
  />
</div>

<style>
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
