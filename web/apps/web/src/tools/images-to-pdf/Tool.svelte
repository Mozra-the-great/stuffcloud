<script lang="ts">
  import { Button, FileDrop, Input, Progress, Select, SortableList } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/tools/images-to-pdf.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';
  import { failureText, isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { buildImagesPdf, inspectImageFile, type ImagesRunner } from './client.ts';
  import { imageIssueText } from './issues.ts';
  import {
    FIT_DPIS,
    MAX_MARGIN_MM,
    type LayoutOptions,
    type OrientationChoice,
    type PageSize,
  } from './layout.ts';
  import { fitsImageBytes, MAX_IMAGE_BYTES, MAX_IMAGES } from './limits.ts';
  import { pdfName } from './names.ts';
  import { createImagesPool } from './pool.ts';
  import type { ImageIssue } from './types.ts';

  interface Entry {
    /** Stays with the file while it moves in the list. */
    readonly key: number;
    readonly file: File;
    readonly state: 'reading' | 'ready' | 'failed';
    readonly width: number;
    readonly height: number;
    readonly issue: ImageIssue | undefined;
  }

  interface Result {
    readonly name: string;
    readonly url: string;
    readonly size: number;
    /** The choices and the order it was made from. */
    readonly key: string;
  }

  /** Files of this kind can be picked; the worker looks at the bytes, not at this list. */
  const ACCEPT =
    '.jpg,.jpeg,.png,.webp,.gif,.bmp,image/jpeg,image/png,image/webp,image/gif,image/bmp';

  let runner: ImagesRunner | undefined;
  let controller: AbortController | undefined;
  let nextKey = 0;

  let entries: Entry[] = $state([]);
  let size = $state<PageSize>('a4');
  let orientation = $state<OrientationChoice>('auto');
  let marginText = $state('10');
  let dpiText = $state('150');
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  let result: Result | undefined = $state();
  let status = $state('');
  let error = $state('');

  const readyEntries = $derived(entries.filter((entry) => entry.state === 'ready'));
  const reading = $derived(entries.some((entry) => entry.state === 'reading'));
  const margin = $derived(/^\d{1,2}$/.test(marginText.trim()) ? Number(marginText.trim()) : -1);
  const marginValid = $derived(margin >= 0 && margin <= MAX_MARGIN_MM);
  const canMake = $derived(readyEntries.length >= 1 && !reading && !working && marginValid);
  const fitted = $derived(size === 'fit');
  // What a finished PDF was made from: the choices and the images that went in, in order.
  const settingsKey = $derived(
    JSON.stringify([size, orientation, margin, dpiText, readyEntries.map((entry) => entry.key)]),
  );

  const sizeOptions = $derived([
    { value: 'a4', label: t('img2pdf.size.a4') },
    { value: 'letter', label: t('img2pdf.size.letter') },
    { value: 'fit', label: t('img2pdf.size.fit') },
  ]);
  const orientationOptions = $derived([
    { value: 'auto', label: t('img2pdf.orientation.auto') },
    { value: 'portrait', label: t('img2pdf.orientation.portrait') },
    { value: 'landscape', label: t('img2pdf.orientation.landscape') },
  ]);
  const dpiOptions = $derived(
    FIT_DPIS.map((dpi) => ({ value: String(dpi), label: t('img2pdf.dpi.option', { dpi }) })),
  );

  $effect(() => () => {
    controller?.abort();
    runner?.terminate();
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
    }
  });

  // A finished PDF no longer matches the page once the choices or the order change.
  $effect(() => {
    const key = settingsKey;
    untrack(() => {
      if (result !== undefined && result.key !== key) {
        forgetResult();
        status = t('img2pdf.outdated');
      }
    });
  });

  function pool(): ImagesRunner {
    runner ??= createImagesPool();
    return runner;
  }

  function forgetResult(): void {
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
      result = undefined;
    }
  }

  function update(key: number, patch: Partial<Entry>): void {
    entries = entries.map((entry) => (entry.key === key ? { ...entry, ...patch } : entry));
  }

  /** A file that cannot be used stays in the list with its reason, and the first one is announced. */
  function fail(entry: Entry, issue: ImageIssue): void {
    update(entry.key, { state: 'failed', issue });
    if (error === '') {
      error = imageIssueText(issue, entry.file.name);
    }
  }

  async function read(entry: Entry): Promise<void> {
    try {
      const output = await inspectImageFile(pool(), entry.file);
      if (output.ok) {
        update(entry.key, { state: 'ready', width: output.width, height: output.height });
      } else {
        fail(entry, output.issue);
      }
    } catch {
      fail(entry, 'failed');
    }
  }

  // kern's FileDrop reports the refused files of a drop first and the accepted ones right after:
  // the second call must not wipe what the first one said.
  let rejectedNow = false;

  function onfiles(files: File[]): void {
    status = '';
    if (!rejectedNow) {
      error = '';
    }
    const room = MAX_IMAGES - entries.length;
    let bytes = entries.reduce((sum, entry) => sum + entry.file.size, 0);
    const added: Entry[] = [];
    let refused = 0;
    for (const file of files) {
      if (added.length >= room || !fitsImageBytes(bytes + file.size)) {
        refused += 1;
        continue;
      }
      bytes += file.size;
      added.push({ key: nextKey, file, state: 'reading', width: 0, height: 0, issue: undefined });
      nextKey += 1;
    }
    entries = [...entries, ...added];
    for (const entry of added) {
      void read(entry);
    }
    if (added.length > 0) {
      status = t('img2pdf.added', { count: added.length });
    }
    if (refused > 0) {
      error = t('img2pdf.refused', {
        max: MAX_IMAGES,
        size: formatBytes(MAX_IMAGE_BYTES, i18n.locale),
      });
    }
  }

  function onreject(files: File[]): void {
    error = t('img2pdf.notImage', { count: files.length });
    rejectedNow = true;
    queueMicrotask(() => {
      rejectedNow = false;
    });
  }

  function move(from: number, to: number): void {
    const moving = entries[from];
    if (moving === undefined || to < 0 || to >= entries.length) {
      return;
    }
    const next = [...entries];
    next.splice(from, 1);
    next.splice(to, 0, moving);
    entries = next;
    status = t('img2pdf.moved', {
      name: moving.file.name,
      position: to + 1,
      total: entries.length,
    });
  }

  function remove(index: number): void {
    const gone = entries[index];
    if (gone === undefined) {
      return;
    }
    entries = entries.filter((_, at) => at !== index);
    error = '';
    status = t('img2pdf.removed', { name: gone.file.name });
    if (entries.length === 0) {
      void focusFirst(PICK);
    }
  }

  function clear(): void {
    entries = [];
    error = '';
    status = t('img2pdf.cleared');
    void focusFirst(PICK);
  }

  async function make(): Promise<void> {
    const ready = readyEntries;
    const key = settingsKey;
    const layout: LayoutOptions = {
      size,
      orientation,
      marginMm: margin,
      fitDpi: Number(dpiText),
    };
    forgetResult();
    error = '';
    status = t('img2pdf.working');
    working = true;
    completed = 0;
    total = ready.length + 1;
    controller = new AbortController();
    const { signal } = controller;
    void focusFirst(CANCEL);
    try {
      const output = await buildImagesPdf(
        pool(),
        ready.map((entry) => entry.file),
        layout,
        {
          signal,
          onProgress: (done, steps) => {
            completed = done;
            total = steps;
          },
        },
      );
      if (output.ok && settingsKey !== key) {
        // The visitor changed the choices or the images while the PDF was made: it is not theirs any more.
        status = t('img2pdf.outdated');
      } else if (output.ok) {
        const blob = new Blob([output.bytes], { type: 'application/pdf' });
        result = {
          name: pdfName(ready.map((entry) => entry.file.name)),
          url: URL.createObjectURL(blob),
          size: blob.size,
          key,
        };
        status = t('img2pdf.done', {
          count: output.pageCount,
          size: formatBytes(blob.size, i18n.locale),
        });
      } else {
        const culprit = output.index === undefined ? undefined : ready[output.index];
        status = '';
        error = imageIssueText(output.issue, culprit?.file.name ?? t('img2pdf.issue.theImages'));
      }
    } catch (failure: unknown) {
      if (isAbort(failure) || signal.aborted) {
        status = t('img2pdf.cancelled');
      } else {
        status = '';
        error = failureText();
      }
    } finally {
      working = false;
      void focusFirst(START, PICK);
    }
  }

  function cancel(): void {
    controller?.abort();
  }
</script>

<ToolFrame id="images-to-pdf">
  <FileDrop
    mode="dispatch"
    multiple
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('img2pdf.drop')}
    buttonLabel={t('img2pdf.dropButton')}
    accept={ACCEPT}
    disabled={working}
    {onfiles}
    {onreject}
  />

  {#if entries.length > 0}
    <SortableList
      items={entries}
      key={(entry: Entry) => entry.key}
      itemLabel={(entry: Entry) => entry.file.name}
      label={t('img2pdf.list')}
      upText={t('pdf.move.up')}
      downText={t('pdf.move.down')}
      removeText={t('pdf.remove')}
      upLabel={t('img2pdf.upLabel', { name: '{name}' })}
      downLabel={t('img2pdf.downLabel', { name: '{name}' })}
      removeLabel={t('img2pdf.removeLabel', { name: '{name}' })}
      onmove={move}
      onremove={remove}
    >
      {#snippet item(entry: Entry)}
        <strong class="name">{entry.file.name}</strong>
        <span class="meta">
          {#if entry.state === 'reading'}
            {t('img2pdf.reading')}
          {:else if entry.state === 'failed' && entry.issue !== undefined}
            <span class="problem">{imageIssueText(entry.issue, entry.file.name)}</span>
          {:else}
            {t('img2pdf.meta', {
              width: entry.width,
              height: entry.height,
              size: formatBytes(entry.file.size, i18n.locale),
            })}
          {/if}
        </span>
      {/snippet}
    </SortableList>
  {/if}

  <div class="options">
    <Select label={t('img2pdf.size')} options={sizeOptions} bind:value={size} />
    {#if !fitted}
      <Select
        label={t('img2pdf.orientation')}
        options={orientationOptions}
        bind:value={orientation}
      />
    {/if}
    <Input
      keepHint
      label={t('img2pdf.margin')}
      hint={t('img2pdf.marginHint', { max: MAX_MARGIN_MM })}
      error={marginValid ? '' : t('img2pdf.marginError', { max: MAX_MARGIN_MM })}
      bind:value={marginText}
      inputmode="numeric"
      autocomplete="off"
    />
    {#if fitted}
      <Select
        label={t('img2pdf.dpi')}
        hint={t('img2pdf.dpiHint')}
        keepHint
        options={dpiOptions}
        bind:value={dpiText}
      />
    {/if}
  </div>

  <div class="actions">
    <Button data-action="start" disabled={!canMake} onclick={() => void make()}>
      {t('img2pdf.start')}
    </Button>
    <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
      {t('pdf.action.cancel')}
    </Button>
    <Button variant="secondary" disabled={entries.length === 0 || working} onclick={clear}>
      {t('img2pdf.clear')}
    </Button>
  </div>
  {#if readyEntries.length < 1 && !working && !reading && result === undefined}
    <p class="hint">{t('img2pdf.needOne')}</p>
  {/if}

  {#if working}
    <Progress
      hideLabel
      label={t('pdf.progress')}
      value={completed}
      max={total}
      valueText={t('pdf.progress.steps', { completed, total })}
    />
  {/if}

  <LiveStatus {status} {error} />

  {#if result !== undefined}
    <div class="result">
      <Button href={result.url} download={result.name}>
        {t('img2pdf.download', { name: result.name })}
      </Button>
    </div>
  {/if}
</ToolFrame>

<style>
  .name {
    display: block;
    overflow-wrap: anywhere;
  }

  .meta {
    display: block;
    font: 13px var(--k-font-mono);
    color: var(--k-fg-muted);
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    max-width: 40rem;
  }

  .actions,
  .result {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .problem {
    color: var(--k-danger);
  }

  .hint {
    margin: 0;
    color: var(--k-fg-muted);
  }
</style>
