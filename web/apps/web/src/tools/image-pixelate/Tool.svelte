<script lang="ts">
  import { Button, FileDrop, Progress, Select, Slider } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/image-pixelate.ts';
  import { MAX_FILE_BYTES, MAX_PIXELS, MAX_SIDE } from '../../images/limits.ts';
  import { paintRaster } from '../../images/paint.ts';
  import type { Raster } from '../../images/raster.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { inspectPixelFile, renderPixelFile, savePixelFile, type PixelRunner } from './client.ts';
  import { pixelIssueText } from './issues.ts';
  import {
    COLOUR_LIMITS,
    DEFAULT_COLOURS,
    DEFAULT_COLUMNS,
    DEFAULT_DITHER,
    DEFAULT_SCALE,
    DITHERS,
    MAX_COLUMNS,
    MIN_COLUMNS,
    SCALES,
    type Dither,
  } from './limits.ts';
  import { pixelName } from './names.ts';
  import { createPixelPool } from './pool.ts';
  import { fitsOutput, gridSize, outputSize } from './pixelate.ts';
  import type { PixelIssue, PixelSettings } from './types.ts';

  interface Entry {
    readonly file: File;
    readonly state: 'reading' | 'ready' | 'failed';
    /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
    readonly width: number;
    readonly height: number;
    readonly issue: PixelIssue | undefined;
  }

  interface Result {
    readonly name: string;
    readonly url: string;
    readonly size: number;
    readonly width: number;
    readonly height: number;
  }

  type Preview =
    | { readonly kind: 'none' | 'loading' | 'failed' }
    | { readonly kind: 'ready'; readonly grid: Raster; readonly colours: number };

  /** Files of this kind can be picked; the worker looks at the bytes, not at this list. */
  const ACCEPT =
    '.jpg,.jpeg,.png,.webp,.gif,.bmp,image/jpeg,image/png,image/webp,image/gif,image/bmp';

  /** A slider sends many values; the picture is redrawn this long after the last one. */
  const REDRAW_DELAY_MS = 250;

  const DITHER_LABELS: Readonly<Record<Dither, MessageKey>> = {
    none: 'pixel.dither.none',
    ordered: 'pixel.dither.ordered',
    diffusion: 'pixel.dither.diffusion',
  };

  let runner: PixelRunner | undefined;
  let controller: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Counts the redraws, so that the answer of an old one is not shown. */
  let generation = 0;
  /** The settings and picture the PNG on the page was made from. */
  let resultKey = '';

  let entry = $state<Entry | undefined>();
  let preview = $state<Preview>({ kind: 'none' });
  // `bind:this` gives `null` again when the canvas goes away.
  let canvas = $state<HTMLCanvasElement | null | undefined>();
  let columns = $state(DEFAULT_COLUMNS);
  let colours = $state(String(DEFAULT_COLOURS));
  let dither = $state<string>(DEFAULT_DITHER);
  let scale = $state<string>(String(DEFAULT_SCALE));
  let working = $state(false);
  let completed = $state(0);
  let total = $state(3);
  let result = $state<Result | undefined>();
  let status = $state('');
  /** A change made the PNG out of date, and nothing newer was said about it. */
  let outdated = false;
  let error = $state('');

  const settings: PixelSettings = $derived({
    columns: Math.min(MAX_COLUMNS, Math.max(MIN_COLUMNS, Math.round(columns))),
    colours: Number(colours),
    dither: dither as Dither,
    scale: scale === 'original' ? 'original' : (Number(scale) as 1 | 2 | 4 | 8 | 16),
  });
  const ready = $derived(entry?.state === 'ready');
  const limited = $derived(settings.colours > 0);
  const fits = $derived(
    entry === undefined || !ready || fitsOutput(settings, entry.width, entry.height),
  );
  const planned = $derived(
    entry === undefined || !ready
      ? undefined
      : outputSize(
          gridSize(entry.width, entry.height, settings.columns),
          settings.scale,
          entry.width,
          entry.height,
        ),
  );
  const canSave = $derived(ready && fits && !working);
  // What a finished PNG was made from: the settings and the picture.
  const settingsKey = $derived(JSON.stringify([settings, entry?.file.name, entry?.file.size]));

  const colourOptions = $derived(
    COLOUR_LIMITS.map((value) => ({
      value: String(value),
      label: value === 0 ? t('pixel.colours.none') : t('pixel.colours.count', { count: value }),
    })),
  );
  const ditherOptions = $derived(
    DITHERS.map((value) => ({ value, label: t(DITHER_LABELS[value]) })),
  );
  const scaleOptions = $derived(
    SCALES.map((value) => ({
      value: String(value),
      label:
        value === 'original'
          ? t('pixel.scale.original')
          : value === 1
            ? t('pixel.scale.1')
            : t('pixel.scale.n', { n: value }),
    })),
  );

  $effect(() => {
    if (canvas instanceof HTMLCanvasElement && preview.kind === 'ready') {
      paintRaster(canvas, preview.grid);
    }
  });

  $effect(() => () => {
    clearTimeout(timer);
    controller?.abort();
    forgetResult();
    runner?.terminate();
  });

  // The preview follows the picture and the settings, a moment after the last change.
  $effect(() => {
    const key = settingsKey;
    const isReady = ready;
    untrack(() => {
      clearTimeout(timer);
      if (!isReady || key === '') {
        return;
      }
      timer = setTimeout(() => {
        void redraw();
      }, REDRAW_DELAY_MS);
    });
  });

  // A finished PNG no longer matches the page once the settings or the picture change.
  $effect(() => {
    const key = settingsKey;
    untrack(() => {
      if (result !== undefined && resultKey !== key) {
        forgetResult();
        outdated = true;
        status = t('pixel.outdated');
      }
    });
  });

  function pool(): PixelRunner {
    runner ??= createPixelPool();
    return runner;
  }

  function forgetResult(): void {
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
      result = undefined;
    }
  }

  function fail(issue: PixelIssue): void {
    if (entry === undefined) {
      return;
    }
    entry = { ...entry, state: 'failed', issue };
    error = pixelIssueText(issue, entry.file.name);
  }

  async function read(file: File): Promise<void> {
    try {
      const output = await inspectPixelFile(pool(), file);
      if (entry?.file !== file) {
        // Another picture was chosen while this one was read.
        return;
      }
      if (output.ok) {
        entry = {
          file,
          state: 'ready',
          width: output.width,
          height: output.height,
          issue: undefined,
        };
        status = t('pixel.added', { name: file.name });
      } else {
        fail(output.issue);
      }
    } catch {
      if (entry?.file === file) {
        fail('failed');
      }
    }
  }

  async function redraw(): Promise<void> {
    const current = entry;
    if (current?.state !== 'ready') {
      return;
    }
    generation += 1;
    const mine = generation;
    preview = preview.kind === 'ready' ? preview : { kind: 'loading' };
    try {
      // A plain copy: the settings are reactive proxies, which a worker message cannot carry.
      const output = await renderPixelFile(pool(), current.file, $state.snapshot(settings));
      if (mine !== generation) {
        return;
      }
      if (output.ok) {
        preview = { kind: 'ready', grid: output.grid, colours: output.colours };
        // The preview comes by itself: it never takes the place of news about the PNG.
        if (!working && result === undefined) {
          const drawn = t('pixel.preview.status', {
            columns: output.grid.width,
            rows: output.grid.height,
            count: output.colours,
          });
          status = outdated ? `${t('pixel.outdated')} ${drawn}` : drawn;
        }
      } else {
        preview = { kind: 'failed' };
        error = pixelIssueText(output.issue, current.file.name);
      }
    } catch {
      if (mine === generation) {
        preview = { kind: 'failed' };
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
      error = pixelIssueText('too-large', file.name);
      return;
    }
    entry = { file, state: 'reading', width: 0, height: 0, issue: undefined };
    void read(file);
  }

  function onreject(files: File[]): void {
    error = t('pixel.rejected', { count: files.length });
    rejectedNow = true;
    queueMicrotask(() => {
      rejectedNow = false;
    });
  }

  /** Forgets the picture, its preview and its result (what a new picture replaces). */
  function clearEntry(): void {
    clearTimeout(timer);
    generation += 1;
    forgetResult();
    outdated = false;
    entry = undefined;
    preview = { kind: 'none' };
  }

  function remove(): void {
    const name = entry?.file.name ?? '';
    clearEntry();
    error = '';
    status = t('pixel.removed', { name });
    // The button that was pressed is gone: the focus goes to the picker.
    void focusFirst(PICK);
  }

  async function save(): Promise<void> {
    const current = entry;
    if (current === undefined) {
      return;
    }
    const key = settingsKey;
    const chosen = $state.snapshot(settings);
    forgetResult();
    outdated = false;
    error = '';
    status = t('pixel.working');
    working = true;
    completed = 0;
    total = 3;
    const own = new AbortController();
    controller = own;
    void focusFirst(CANCEL);
    try {
      const output = await savePixelFile(pool(), current.file, chosen, {
        signal: own.signal,
        onProgress: (done, all) => {
          completed = done;
          total = all;
        },
      });
      if (!output.ok) {
        status = '';
        error = pixelIssueText(output.issue, current.file.name);
      } else {
        const name = pixelName(current.file.name);
        result = {
          name,
          url: URL.createObjectURL(output.blob),
          size: output.blob.size,
          width: output.width,
          height: output.height,
        };
        resultKey = key;
        status = t('pixel.done', {
          name,
          width: output.width,
          height: output.height,
          size: formatBytes(output.blob.size, i18n.locale),
        });
      }
    } catch (failure: unknown) {
      if (isAbort(failure) || own.signal.aborted) {
        status = t('pixel.cancelled');
      } else {
        status = '';
        error = t('pixel.crashed');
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

<ToolFrame id="image-pixelate">
  <FileDrop
    mode="dispatch"
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('pixel.drop')}
    buttonLabel={t('pixel.dropButton')}
    accept={ACCEPT}
    disabled={working}
    {onfiles}
    {onreject}
  />

  {#if entry !== undefined}
    <ul class="files" aria-label={t('pixel.preview')}>
      <li>
        <span class="file-name">{entry.file.name}</span>
        <span class="meta">
          {#if entry.state === 'reading'}
            {t('pixel.reading')}
          {:else if entry.state === 'failed' && entry.issue !== undefined}
            <span class="problem">{pixelIssueText(entry.issue, entry.file.name)}</span>
          {:else}
            {t('pixel.meta', {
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
          aria-label={t('pixel.removeLabel', { name: entry.file.name })}
          onclick={remove}
        >
          {t('pixel.remove')}
        </Button>
      </li>
    </ul>
  {/if}

  {#if ready && entry !== undefined}
    <section class="group">
      <h2 class="sub">{t('pixel.settings')}</h2>
      <div class="options">
        <Slider
          label={t('pixel.columns')}
          hint={t('pixel.columns.hint')}
          min={MIN_COLUMNS}
          max={MAX_COLUMNS}
          step={1}
          showValue
          disabled={working}
          bind:value={columns}
        />
        <Select
          label={t('pixel.colours')}
          hint={t('pixel.colours.hint')}
          options={colourOptions}
          bind:value={colours}
          disabled={working}
        />
        <Select
          label={t('pixel.dither')}
          options={ditherOptions}
          bind:value={dither}
          disabled={working || !limited}
          hint={limited ? t('pixel.dither.hint') : t('pixel.dither.needsLimit')}
        />
        <Select
          label={t('pixel.scale')}
          options={scaleOptions}
          bind:value={scale}
          disabled={working}
        />
        {#if !fits}
          <p class="problem">
            {t('pixel.size.tooBig', { max: MAX_PIXELS / 1_000_000, side: MAX_SIDE })}
          </p>
        {:else if planned !== undefined}
          <p class="hint">{t('pixel.size', planned)}</p>
        {/if}
      </div>
    </section>

    <section class="group">
      <h2 class="sub">{t('pixel.preview')}</h2>
      {#if preview.kind === 'ready'}
        <div
          class="stage"
          role="img"
          aria-label={t('pixel.preview.alt', {
            name: entry.file.name,
            columns: preview.grid.width,
            rows: preview.grid.height,
            count: preview.colours,
          })}
        >
          <canvas bind:this={canvas} class="picture"></canvas>
        </div>
      {:else if preview.kind === 'failed'}
        <p class="problem">{t('pixel.preview.failed')}</p>
      {:else}
        <p class="hint">{t('pixel.preview.drawing')}</p>
      {/if}
    </section>
  {/if}

  <div class="actions">
    <Button data-action="start" disabled={!canSave} onclick={() => void save()}>
      {t('pixel.save')}
    </Button>
    <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
      {t('pdf.action.cancel')}
    </Button>
  </div>
  {#if entry === undefined && result === undefined}
    <p class="hint">{t('pixel.needOne')}</p>
  {/if}

  {#if working}
    <!-- The tool's own boxes do not stretch (ToolFrame): without a width the bar has none and cannot be seen. -->
    <div class="progress">
      <Progress
        hideLabel
        label={t('pdf.progress')}
        value={completed}
        max={total}
        valueText={t('pdf.progress.steps', { completed, total })}
      />
    </div>
  {/if}

  <LiveStatus {status} {error} />

  {#if result !== undefined}
    <section class="group">
      <h2 class="sub">{t('pixel.result')}</h2>
      <ul class="files" aria-label={t('pixel.result')}>
        <li>
          <span class="file-name">{result.name}</span>
          <span class="meta">
            {t('pixel.meta', {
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
            aria-label={t('pixel.download', { name: result.name })}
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
    gap: var(--k-space-4);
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

  /* Transparent cells show the stage through them, in a grid of two tones of the theme. */
  .stage {
    max-width: 40rem;
    background: conic-gradient(
        var(--k-bg-stage) 25%,
        var(--k-line) 0 50%,
        var(--k-bg-stage) 0 75%,
        var(--k-line) 0
      )
      0 0 / var(--k-space-4) var(--k-space-4);
    line-height: 0;
  }

  .picture {
    display: block;
    width: 100%;
    height: auto;
    image-rendering: pixelated;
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
