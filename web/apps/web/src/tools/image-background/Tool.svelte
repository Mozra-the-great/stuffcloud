<script lang="ts">
  import { Button, FileDrop, Progress, Select } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/tools/image-background.ts';
  import { MAX_FILE_BYTES } from '../../images/limits.ts';
  import { paintRaster } from '../../images/paint.ts';
  import type { Raster } from '../../images/raster.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { cutBackground, inspectCutFile, previewCutFile, type CutRunner } from './client.ts';
  import { cutIssueText } from './issues.ts';
  import {
    DEFAULT_EDGES,
    DOWNLOAD_BYTES,
    DOWNLOAD_GZIP_BYTES,
    EDGES,
    PREVIEW_SIDE,
    STEPS,
    type Edges,
  } from './limits.ts';
  import { cutoutName } from './names.ts';
  import { createCutPool } from './pool.ts';
  import { describeProgress, type Phase } from './progress.ts';
  import type { CutIssue } from './types.ts';

  interface Entry {
    readonly file: File;
    readonly state: 'reading' | 'ready' | 'failed';
    readonly width: number;
    readonly height: number;
    readonly issue: CutIssue | undefined;
  }

  interface Result {
    readonly name: string;
    readonly url: string;
    readonly size: number;
    readonly width: number;
    readonly height: number;
    readonly preview: Raster;
  }

  /** Files of this kind can be picked; the worker looks at the bytes, not at this list. */
  const ACCEPT =
    '.jpg,.jpeg,.png,.webp,.gif,.bmp,image/jpeg,image/png,image/webp,image/gif,image/bmp';

  let runner: CutRunner | undefined;
  let controller: AbortController | undefined;
  /** The last phase that was announced: a download reports every piece, the page speaks once. */
  let spoken = '';

  let entry = $state<Entry | undefined>();
  let original = $state<Raster | undefined>();
  let originalCanvas = $state<HTMLCanvasElement | null | undefined>();
  let resultCanvas = $state<HTMLCanvasElement | null | undefined>();
  let edges = $state<string>(DEFAULT_EDGES);
  let working = $state(false);
  let completed = $state(0);
  let total = $state(STEPS);
  let result = $state<Result | undefined>();
  /** True once a cut finished: the browser has the model, so the next one needs no download. */
  let modelSeen = $state(false);
  let status = $state('');
  let error = $state('');

  const ready = $derived(entry?.state === 'ready');
  const phase: Phase = $derived(describeProgress(completed, total));
  const settingsKey = $derived(JSON.stringify([edges, entry?.file.name, entry?.file.size]));
  let resultKey = '';

  const edgeOptions = $derived(
    EDGES.map((value) => ({
      value,
      label: value === 'soft' ? t('bg.edges.soft') : t('bg.edges.sharp'),
    })),
  );

  function phaseText(current: Phase): string {
    switch (current.phase) {
      case 'download':
        return t('bg.phase.download', {
          loaded: formatBytes(current.loaded, i18n.locale),
          of: formatBytes(current.of, i18n.locale),
        });
      case 'finding':
        return t('bg.phase.finding');
      case 'cutting':
        return t('bg.phase.cutting');
      case 'saving':
        return t('bg.phase.saving');
      case 'done':
        return t('bg.phase.done');
    }
  }

  $effect(() => {
    if (originalCanvas instanceof HTMLCanvasElement && original !== undefined) {
      paintRaster(originalCanvas, original);
    }
  });

  $effect(() => {
    if (resultCanvas instanceof HTMLCanvasElement && result !== undefined) {
      paintRaster(resultCanvas, result.preview);
    }
  });

  $effect(() => () => {
    controller?.abort();
    forgetResult();
    runner?.terminate();
  });

  // A finished cut no longer matches the page once the picture or the edges change.
  $effect(() => {
    const key = settingsKey;
    untrack(() => {
      if (result !== undefined && resultKey !== key) {
        forgetResult();
        status = t('bg.outdated');
      }
    });
  });

  function pool(): CutRunner {
    runner ??= createCutPool();
    return runner;
  }

  function forgetResult(): void {
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
      result = undefined;
    }
  }

  /** True while `file` is still the picture on the page (another one may have been chosen meanwhile). */
  function isCurrent(file: File): boolean {
    return entry?.file === file;
  }

  function fail(issue: CutIssue): void {
    if (entry === undefined) {
      return;
    }
    entry = { ...entry, state: 'failed', issue };
    error = cutIssueText(issue, entry.file.name);
  }

  /** A smaller copy of the picture to show; without it the page still works, so a failure is not reported. */
  async function draw(file: File): Promise<Raster | undefined> {
    try {
      const shown = await previewCutFile(pool(), file, PREVIEW_SIDE);
      return isCurrent(file) && shown.ok ? shown.raster : undefined;
    } catch {
      return undefined;
    }
  }

  async function read(file: File): Promise<void> {
    try {
      const output = await inspectCutFile(pool(), file);
      if (!isCurrent(file)) {
        return;
      }
      if (!output.ok) {
        fail(output.issue);
        return;
      }
      entry = {
        file,
        state: 'ready',
        width: output.width,
        height: output.height,
        issue: undefined,
      };
      status = t('bg.added', { name: file.name });
      original = await draw(file);
    } catch {
      if (isCurrent(file)) {
        fail('failed');
      }
    }
  }

  let rejectedNow = false;

  function onfiles(files: File[]): void {
    const [file] = files;
    if (file === undefined) {
      return;
    }
    status = '';
    if (!rejectedNow) {
      error = '';
    }
    clearEntry();
    if (file.size > MAX_FILE_BYTES) {
      entry = { file, state: 'failed', width: 0, height: 0, issue: 'too-large' };
      error = cutIssueText('too-large', file.name);
      return;
    }
    entry = { file, state: 'reading', width: 0, height: 0, issue: undefined };
    void read(file);
  }

  function onreject(files: File[]): void {
    error = t('bg.rejected', { count: files.length });
    rejectedNow = true;
    queueMicrotask(() => {
      rejectedNow = false;
    });
  }

  function clearEntry(): void {
    forgetResult();
    entry = undefined;
    original = undefined;
  }

  function remove(): void {
    const name = entry?.file.name ?? '';
    clearEntry();
    error = '';
    status = t('bg.removed', { name });
    void focusFirst(PICK);
  }

  function announce(current: Phase): void {
    // The bytes of a download change many times a second: speak the phase once, not every piece.
    if (spoken !== current.phase) {
      spoken = current.phase;
      status = phaseText(current);
    }
  }

  async function cut(): Promise<void> {
    const current = entry;
    if (current === undefined) {
      return;
    }
    const key = settingsKey;
    const chosen = { edges: edges as Edges };
    forgetResult();
    error = '';
    spoken = '';
    status = t('bg.working');
    working = true;
    completed = 0;
    total = STEPS;
    const own = new AbortController();
    controller = own;
    void focusFirst(CANCEL);
    try {
      const output = await cutBackground(pool(), current.file, chosen, {
        signal: own.signal,
        onProgress: (done, all) => {
          completed = done;
          total = all;
          announce(describeProgress(done, all));
        },
      });
      if (!output.ok) {
        status = '';
        error = cutIssueText(output.issue, current.file.name);
      } else {
        const name = cutoutName(current.file.name);
        result = {
          name,
          url: URL.createObjectURL(output.blob),
          size: output.blob.size,
          width: output.width,
          height: output.height,
          preview: output.preview,
        };
        resultKey = key;
        modelSeen = true;
        status = t('bg.done', {
          name,
          width: output.width,
          height: output.height,
          size: formatBytes(output.blob.size, i18n.locale),
        });
      }
    } catch (failure: unknown) {
      if (isAbort(failure) || own.signal.aborted) {
        status = t('bg.cancelled');
        // Cancelling stops the worker, and the model with it: the next cut loads it again (from the browser's copy).
        modelSeen = false;
      } else {
        status = '';
        error = t('bg.crashed');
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

<ToolFrame id="image-background">
  <FileDrop
    mode="dispatch"
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('bg.drop')}
    buttonLabel={t('bg.dropButton')}
    accept={ACCEPT}
    disabled={working}
    {onfiles}
    {onreject}
  />

  {#if entry !== undefined}
    <ul class="files" aria-label={t('bg.list')}>
      <li>
        <span class="file-name">{entry.file.name}</span>
        <span class="meta">
          {#if entry.state === 'reading'}
            {t('bg.reading')}
          {:else if entry.state === 'failed' && entry.issue !== undefined}
            <span class="problem">{cutIssueText(entry.issue, entry.file.name)}</span>
          {:else}
            {t('bg.meta', {
              width: entry.width,
              height: entry.height,
              size: formatBytes(entry.file.size, i18n.locale),
            })}
          {/if}
        </span>
        <Button
          variant="secondary"
          size="sm"
          disabled={working}
          aria-label={t('bg.removeLabel', { name: entry.file.name })}
          onclick={remove}
        >
          {t('bg.remove')}
        </Button>
      </li>
    </ul>
  {/if}

  {#if ready && entry !== undefined}
    <section class="group">
      <h2 class="sub">{t('bg.settings')}</h2>
      <div class="options">
        <Select
          label={t('bg.edges')}
          hint={t('bg.edges.hint')}
          options={edgeOptions}
          bind:value={edges}
          disabled={working}
        />
        <p class="hint">{t('bg.limits')}</p>
        <p class="hint">
          {modelSeen
            ? t('bg.download.cached')
            : t('bg.download.note', { size: formatBytes(DOWNLOAD_GZIP_BYTES, i18n.locale) })}
        </p>
      </div>
    </section>

    {#if original !== undefined}
      <section class="group">
        <h2 class="sub">{t('bg.original')}</h2>
        <div class="stage" role="img" aria-label={t('bg.original.alt', { name: entry.file.name })}>
          <canvas bind:this={originalCanvas} class="picture"></canvas>
        </div>
      </section>
    {/if}
  {/if}

  <div class="actions">
    <Button data-action="start" disabled={!ready || working} onclick={() => void cut()}>
      {t('bg.cut')}
    </Button>
    <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
      {t('pdf.action.cancel')}
    </Button>
  </div>
  {#if entry === undefined}
    <p class="hint">{t('bg.needOne')}</p>
  {/if}

  {#if working}
    <!-- The tool's own boxes do not stretch (ToolFrame): without a width the bar has none and cannot be seen. -->
    <div class="progress">
      <Progress
        hideLabel
        label={t('pdf.progress')}
        value={phase.phase === 'download' ? phase.loaded : completed - (total - STEPS)}
        max={phase.phase === 'download' ? DOWNLOAD_BYTES : STEPS}
        valueText={phaseText(phase)}
      />
      <p class="hint" aria-hidden="true">{phaseText(phase)}</p>
    </div>
  {/if}

  <LiveStatus {status} {error} />

  {#if result !== undefined && entry !== undefined}
    <section class="group">
      <h2 class="sub">{t('bg.result')}</h2>
      <div
        class="stage checks"
        role="img"
        aria-label={t('bg.result.alt', { name: entry.file.name })}
      >
        <canvas bind:this={resultCanvas} class="picture"></canvas>
      </div>
      <ul class="files" aria-label={t('bg.result')}>
        <li>
          <span class="file-name">{result.name}</span>
          <span class="meta">
            {t('bg.meta', {
              width: result.width,
              height: result.height,
              size: formatBytes(result.size, i18n.locale),
            })}
          </span>
          <Button
            variant="secondary"
            size="sm"
            href={result.url}
            download={result.name}
            aria-label={t('bg.download', { name: result.name })}
          >
            {t('pdf.action.download')}
          </Button>
        </li>
      </ul>
    </section>
  {/if}
</ToolFrame>

<style>
  .meta {
    font: 13px var(--k-font-mono);
    color: var(--k-fg-muted);
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
    max-width: 40rem;
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
  }

  .sub {
    margin: 0;
    font-size: 20px;
    font-weight: 500;
  }

  .stage {
    max-width: 40rem;
    background: var(--k-bg-stage);
    line-height: 0;
  }

  /* A transparent picture shows a chequered backdrop in two tones of the theme. */
  .checks {
    background: conic-gradient(
        var(--k-bg-stage) 25%,
        var(--k-line) 0 50%,
        var(--k-bg-stage) 0 75%,
        var(--k-line) 0
      )
      0 0 / var(--k-space-4) var(--k-space-4);
  }

  .picture {
    display: block;
    width: 100%;
    height: auto;
  }

  .problem {
    margin: 0;
    color: var(--k-danger);
  }

  .hint {
    margin: 0;
    color: var(--k-fg-muted);
  }

  .progress {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    width: 100%;
    max-width: 40rem;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .files {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .files li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--k-space-3);
    padding: var(--k-space-2) var(--k-space-3);
    border: 1px solid var(--k-line-strong);
  }

  .file-name {
    flex: 1 1 12rem;
    overflow-wrap: anywhere;
  }
</style>
