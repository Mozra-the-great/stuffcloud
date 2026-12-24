<script lang="ts">
  import {
    Button,
    Checkbox,
    FileDrop,
    Progress,
    SegmentedControl,
    Select,
    Slider,
  } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/image-convert.ts';
  import {
    fitsTotalBytes,
    MAX_FILE_BYTES,
    MAX_FILES,
    MAX_OUTPUT_BYTES,
    MAX_TOTAL_BYTES,
    PREVIEW_SIDE,
  } from '../../images/limits.ts';
  import { MAX_CREDIT_CHARS, type Credits, type KeepCredits } from '../../images/credits.ts';
  import { previewSize } from '../../images/header.ts';
  import { uniqueNames } from '../../images/names.ts';
  import { paintRaster } from '../../images/paint.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { buildZip, ZipLimitError } from '../../pdf/zip.ts';
  import { describeChange } from './change.ts';
  import { convertImageFile, inspectImageFile, type ConvertRunner } from './client.ts';
  import {
    CONVERT_FORMAT_INFO,
    CONVERT_FORMATS,
    defaultQualityFor,
    sameConvertFormat,
    type ConvertFormat,
    type InputFormat,
  } from './formats.ts';
  import { convertIssueText, type FileIssue } from './issues.ts';
  import { keptText } from './kept.ts';
  import {
    AVIF_DOWNLOAD_BYTES,
    DIFFERENCE_GAIN,
    LIVE_DELAY_MS,
    MAX_AVIF_PIXELS,
    OPTIMISER_DOWNLOAD_BYTES,
  } from './limits.ts';
  import { convertedName, ZIP_NAME } from './names.ts';
  import { createConvertPool } from './pool.ts';
  import { watchPresses } from './press.ts';
  import type { Comparison, ConvertOutput, ConvertSettings } from './types.ts';

  /** The Remove buttons of the list (`data-remove`). */
  const REMOVE = '[data-remove]';

  /** Files of this kind can be picked; the worker looks at the bytes, not at this list. */
  const ACCEPT =
    '.jpg,.jpeg,.png,.webp,.avif,.gif,.bmp,image/jpeg,image/png,image/webp,image/avif,image/gif,image/bmp';

  const FORMAT_LABELS: Readonly<Record<ConvertFormat, MessageKey>> = {
    png: 'imgconv.format.png',
    jpeg: 'imgconv.format.jpeg',
    webp: 'imgconv.format.webp',
    avif: 'imgconv.format.avif',
  };

  type View = 'original' | 'result' | 'difference';

  /** A finished conversion: the file, ready to download. */
  interface Done {
    readonly url: string;
    readonly blob: Blob;
    readonly size: number;
    readonly width: number;
    readonly height: number;
    readonly crc32: number;
    readonly format: ConvertFormat;
    readonly kept: Credits;
  }

  type Outcome =
    | { readonly kind: 'none' }
    | { readonly kind: 'working'; readonly live?: AbortController }
    | { readonly kind: 'done'; readonly done: Done }
    | { readonly kind: 'failed'; readonly issue: FileIssue };

  interface Entry {
    /** Stays with the file while the list changes. */
    readonly key: number;
    readonly file: File;
    readonly state: 'reading' | 'ready' | 'failed';
    /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
    readonly width: number;
    readonly height: number;
    /** What the file is (its header says), once it is read. */
    readonly kind: InputFormat | undefined;
    readonly issue: FileIssue | undefined;
    readonly outcome: Outcome;
  }

  /** The comparison on the page: made for one picture. */
  type Compare =
    | { readonly state: 'none' }
    | { readonly state: 'loading' | 'failed' | 'unavailable'; readonly key: number }
    | { readonly state: 'ready'; readonly key: number; readonly comparison: Comparison };

  let runner: ConvertRunner | undefined;
  /** Stops the batch. */
  let controller: AbortController | undefined;
  /** Stops the live conversion of the compared picture. */
  let liveController: AbortController | undefined;
  let nextKey = 0;
  /** What a worker answers is shown only after a press that is under way: it can move what is being pressed. */
  const presses = watchPresses(window);

  let entries = $state<Entry[]>([]);
  let compare = $state<Compare>({ state: 'none' });
  // `bind:this` gives `null` again when the canvas goes away (a picture removed).
  let canvas = $state<HTMLCanvasElement | null | undefined>();
  let focusValue = $state('');
  let view = $state<View>('result');
  let format = $state<ConvertFormat | 'same'>('same');
  let quality = $state(defaultQualityFor('same'));
  let optimisePng = $state(true);
  let keepAuthor = $state(false);
  let keepCopyright = $state(false);
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  let zip = $state<{ url: string; name: string; size: number } | undefined>();
  let status = $state('');
  let error = $state('');

  const keep: KeepCredits = $derived({ author: keepAuthor, copyright: keepCopyright });
  const keeping = $derived(keepAuthor || keepCopyright);
  const settings: ConvertSettings = $derived({ format, quality, optimisePng, keep });
  /** What a finished conversion was made from: results are valid for these settings only. */
  const settingsKey = $derived(JSON.stringify(settings));
  const readyEntries = $derived(entries.filter((entry) => entry.state === 'ready'));
  const reading = $derived(entries.some((entry) => entry.state === 'reading'));
  const focus = $derived(
    readyEntries.find((entry) => String(entry.key) === focusValue) ?? readyEntries[0],
  );
  const focusKey = $derived(focus?.key);
  const doneEntries = $derived(
    entries.flatMap((entry) =>
      entry.outcome.kind === 'done' ? [{ entry, done: entry.outcome.done }] : [],
    ),
  );
  const names = $derived(
    uniqueNames(
      doneEntries.map(({ entry, done }) =>
        convertedName(entry.file.name, entry.kind ?? 'png', done.format),
      ),
    ),
  );
  const archiveKey = $derived(doneEntries.map(({ done }) => done.url).join('|'));
  const canStart = $derived(readyEntries.length >= 1 && !reading && !working);

  // What the settings mean for the files in the list: the quality counts for a lossy result, the
  // optimiser for a PNG one, the AVIF note for AVIF.
  const outcomes = $derived(
    format === 'same'
      ? new Set(readyEntries.map((entry) => sameConvertFormat(entry.kind ?? 'png')))
      : new Set<ConvertFormat>([format]),
  );
  const lossy = $derived([...outcomes].some((result) => CONVERT_FORMAT_INFO[result].lossy));
  const pngResult = $derived(outcomes.has('png'));
  const avifResult = $derived(outcomes.has('avif'));

  const formatOptions = $derived([
    { value: 'same', label: t('imgconv.format.same') },
    ...CONVERT_FORMATS.map((value) => ({ value, label: t(FORMAT_LABELS[value]) })),
  ]);
  const viewOptions = $derived([
    { value: 'original', label: t('imgconv.view.original') },
    { value: 'result', label: t('imgconv.view.result') },
    { value: 'difference', label: t('imgconv.view.difference') },
  ]);
  const focusOptions = $derived(
    readyEntries.map((entry) => ({ value: String(entry.key), label: entry.file.name })),
  );

  const shown = $derived(compare.state === 'ready' ? compare.comparison[view] : undefined);
  const focusDone = $derived(focus?.outcome.kind === 'done' ? focus.outcome.done : undefined);
  const shownAlt = $derived.by(() => {
    if (focus === undefined || focusDone === undefined) {
      return '';
    }
    const name = focus.file.name;
    if (view === 'difference') {
      return t('imgconv.compare.alt.difference', { name });
    }
    const base = { name, width: focusDone.width, height: focusDone.height };
    return view === 'original'
      ? t('imgconv.compare.alt.original', base)
      : t('imgconv.compare.alt.result', { ...base, format: t(FORMAT_LABELS[focusDone.format]) });
  });
  function pixels(length: number): string {
    return `${String(length)}px`;
  }

  /**
   * The size the picture is drawn at (never shown larger), known from the header: its place is kept while
   * it is converted, so the settings below do not move when it arrives.
   */
  const stage = $derived(
    focus === undefined ? undefined : previewSize(focus.width, focus.height, PREVIEW_SIDE),
  );

  $effect(() => {
    if (canvas instanceof HTMLCanvasElement && shown !== undefined) {
      paintRaster(canvas, shown);
    }
  });

  $effect(() => () => {
    controller?.abort();
    liveController?.abort();
    forgetResults();
    runner?.terminate();
    presses.stop();
  });

  // The quality starts where the chosen format has it: the scales of the formats differ.
  let lastFormat: ConvertFormat | 'same' = 'same';
  $effect(() => {
    const chosen = format;
    untrack(() => {
      if (chosen !== lastFormat) {
        lastFormat = chosen;
        quality = defaultQualityFor(chosen);
      }
    });
  });

  // Finished results no longer match the page once the settings change.
  let resultsKey: string | undefined;
  $effect(() => {
    const key = settingsKey;
    untrack(() => {
      if (key === resultsKey) {
        return;
      }
      resultsKey = key;
      liveController?.abort();
      const had = entries.some((entry) => entry.outcome.kind === 'done');
      forgetResults();
      compare = { state: 'none' };
      if (had) {
        status = t('imgconv.reset');
      }
    });
  });

  // The ZIP of the finished pictures follows them.
  $effect(() => {
    const key = archiveKey;
    untrack(() => {
      makeArchive(key);
    });
  });

  // The compared picture is converted for real whenever it or the settings change: the size shown
  // is the size of the file the visitor gets, not an estimate.
  $effect(() => {
    const key = focusKey;
    const settled = settingsKey;
    if (key === undefined || working) {
      return;
    }
    const timer = setTimeout(() => {
      void runLive(key, settled);
    }, LIVE_DELAY_MS);
    return () => {
      clearTimeout(timer);
    };
  });

  function pool(): ConvertRunner {
    runner ??= createConvertPool();
    return runner;
  }

  function update(key: number, patch: Partial<Entry>): void {
    entries = entries.map((entry) => (entry.key === key ? { ...entry, ...patch } : entry));
  }

  /** Lets go of every finished file (the object URLs) and of the ZIP; the entries are ready for a new run. */
  function forgetResults(): void {
    for (const entry of entries) {
      if (entry.outcome.kind === 'done') {
        URL.revokeObjectURL(entry.outcome.done.url);
      }
    }
    entries = entries.map((entry) =>
      entry.outcome.kind === 'none' ? entry : { ...entry, outcome: { kind: 'none' } },
    );
    dropArchive();
  }

  function dropArchive(): void {
    if (zip !== undefined) {
      URL.revokeObjectURL(zip.url);
      zip = undefined;
    }
  }

  /** `key` lists the finished files, separated by `|`: two or more make a ZIP. */
  function makeArchive(key: string): void {
    dropArchive();
    if (!key.includes('|')) {
      return;
    }
    try {
      const archive = buildZip(
        doneEntries.map(({ done }, at) => ({
          name: names[at] ?? `image-${String(at + 1)}`,
          data: done.blob,
          size: done.size,
          crc32: done.crc32,
        })),
      );
      zip = { url: URL.createObjectURL(archive), name: ZIP_NAME, size: archive.size };
    } catch (failure: unknown) {
      if (!(failure instanceof ZipLimitError)) {
        throw failure;
      }
      error = t('imgconv.noZip');
    }
  }

  /** A file that cannot be used stays in the list with its reason, and the first one is announced. */
  function fail(entry: Entry, issue: FileIssue): void {
    if (!entries.some((candidate) => candidate.key === entry.key)) {
      // The picture was removed while it was being read.
      return;
    }
    update(entry.key, { state: 'failed', issue });
    if (error === '') {
      error = convertIssueText(issue, entry.file.name);
    }
  }

  async function read(entry: Entry): Promise<void> {
    try {
      const output = await inspectImageFile(pool(), entry.file);
      await presses.released();
      if (output.ok) {
        update(entry.key, {
          state: 'ready',
          width: output.width,
          height: output.height,
          kind: output.format,
        });
      } else {
        fail(entry, output.issue);
      }
    } catch {
      fail(entry, 'failed');
    }
  }

  /** Turns the answer of a successful job into the finished file of `key`. */
  function accept(key: number, output: Extract<ConvertOutput, { ok: true }>): Done {
    const before = entries.find((entry) => entry.key === key)?.outcome;
    if (before?.kind === 'done') {
      URL.revokeObjectURL(before.done.url);
    }
    const done: Done = {
      url: URL.createObjectURL(output.blob),
      blob: output.blob,
      size: output.blob.size,
      width: output.width,
      height: output.height,
      crc32: output.crc32,
      format: output.format,
      kept: output.kept,
    };
    update(key, { outcome: { kind: 'done', done } });
    return done;
  }

  function comparisonOf(key: number, output: Extract<ConvertOutput, { ok: true }>): Compare {
    return output.comparison === undefined
      ? { state: 'unavailable', key }
      : { state: 'ready', key, comparison: output.comparison };
  }

  /** The line that says how much smaller (or larger) the result is. */
  function changeText(before: number, after: number): string {
    const change = describeChange(before, after);
    if (change.kind === 'same') {
      return t('imgconv.change.same');
    }
    return t(change.kind === 'smaller' ? 'imgconv.change.smaller' : 'imgconv.change.larger', {
      percent: change.percent,
    });
  }

  function psnrText(psnr: number): string {
    const digits = { minimumFractionDigits: 1, maximumFractionDigits: 1 };
    return t('imgconv.compare.psnr', { value: i18n.number(psnr, digits) });
  }

  function sizesText(entry: Entry, done: Done): string {
    return t('imgconv.compare.sizes', {
      before: formatBytes(entry.file.size, i18n.locale),
      after: formatBytes(done.size, i18n.locale),
      change: changeText(entry.file.size, done.size),
    });
  }

  /** Converts the compared picture with the current settings and draws what came out. */
  async function runLive(key: number, settled: string): Promise<void> {
    const entry = entries.find((candidate) => candidate.key === key);
    if (entry?.state !== 'ready') {
      return;
    }
    if (entry.outcome.kind === 'done' && compare.state === 'ready' && compare.key === key) {
      // Converted with these settings already (the batch did it).
      return;
    }
    liveController?.abort();
    const own = new AbortController();
    liveController = own;
    const snapshot = settings;
    compare = { state: 'loading', key };
    // A finished file stays what it is (and keeps its link) while the comparison is made again; anything else says "converting".
    const previous = entry.outcome;
    if (previous.kind !== 'done') {
      update(key, { outcome: { kind: 'working', live: own } });
    }
    // An aborted run gives the picture back what it had, unless a batch took the picture over meanwhile (its `working` has no `live`).
    const release = (): void => {
      const now = entries.find((candidate) => candidate.key === key)?.outcome;
      if (now?.kind === 'working' && now.live === own) {
        update(key, { outcome: previous });
      }
    };
    try {
      const output = await convertImageFile(pool(), entry.file, snapshot, PREVIEW_SIDE, {
        signal: own.signal,
      });
      await presses.released();
      if (own.signal.aborted || settingsKey !== settled) {
        release();
        return;
      }
      if (!output.ok) {
        if (previous.kind === 'done') {
          URL.revokeObjectURL(previous.done.url);
        }
        update(key, { outcome: { kind: 'failed', issue: output.issue } });
        compare = { state: 'failed', key };
        error = convertIssueText(output.issue, entry.file.name);
        return;
      }
      error = '';
      status = [sizesText(entry, accept(key, output)), keptText(keep, output.kept)]
        .filter((text) => text !== '')
        .join(' ');
      compare = comparisonOf(key, output);
    } catch (failure: unknown) {
      if (isAbort(failure) || own.signal.aborted) {
        release();
        return;
      }
      if (previous.kind === 'done') {
        URL.revokeObjectURL(previous.done.url);
      }
      update(key, { outcome: { kind: 'failed', issue: 'failed' } });
      compare = { state: 'failed', key };
      error = convertIssueText('failed', entry.file.name);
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
    const room = MAX_FILES - entries.length;
    let bytes = entries.reduce((sum, entry) => sum + entry.file.size, 0);
    const added: Entry[] = [];
    let refused = 0;
    for (const file of files) {
      if (
        added.length >= room ||
        file.size > MAX_FILE_BYTES ||
        !fitsTotalBytes(bytes + file.size)
      ) {
        refused += 1;
        continue;
      }
      bytes += file.size;
      added.push({
        key: nextKey,
        file,
        state: 'reading',
        width: 0,
        height: 0,
        kind: undefined,
        issue: undefined,
        outcome: { kind: 'none' },
      });
      nextKey += 1;
    }
    entries = [...entries, ...added];
    for (const entry of added) {
      void read(entry);
    }
    if (added.length > 0) {
      status = t('imgconv.added', { count: added.length });
    }
    if (refused > 0) {
      error = t('imgconv.refused', {
        max: MAX_FILES,
        fileSize: formatBytes(MAX_FILE_BYTES, i18n.locale),
        size: formatBytes(MAX_TOTAL_BYTES, i18n.locale),
      });
    }
  }

  function onreject(files: File[]): void {
    error = t('imgconv.notImage', { count: files.length });
    rejectedNow = true;
    queueMicrotask(() => {
      rejectedNow = false;
    });
  }

  function remove(entry: Entry): void {
    if (entry.outcome.kind === 'done') {
      URL.revokeObjectURL(entry.outcome.done.url);
    }
    if (compare.state !== 'none' && compare.key === entry.key) {
      liveController?.abort();
      compare = { state: 'none' };
    }
    entries = entries.filter((candidate) => candidate.key !== entry.key);
    error = '';
    status = t('imgconv.removed', { name: entry.file.name });
    // The button that was pressed is gone: the focus goes to the next picture's, or to the picker.
    void focusFirst(REMOVE, PICK);
  }

  function clear(): void {
    liveController?.abort();
    forgetResults();
    compare = { state: 'none' };
    entries = [];
    error = '';
    status = t('imgconv.cleared');
    void focusFirst(PICK);
  }

  /** Converts every picture that has no result yet, the compared one with its comparison, and shows each result as it comes. */
  async function convertAll(): Promise<void> {
    const jobs = readyEntries.filter((entry) => entry.outcome.kind !== 'done');
    const key = settingsKey;
    const chosen = settings;
    const compared = focusKey;
    liveController?.abort();
    error = '';
    status = t('imgconv.working');
    working = true;
    const steps = jobs.map(() => 0);
    completed = 0;
    total = Math.max(1, jobs.length * 3);
    const own = new AbortController();
    controller = own;
    void focusFirst(CANCEL);
    let bytes = readyEntries.reduce(
      (sum, entry) => sum + (entry.outcome.kind === 'done' ? entry.outcome.done.size : 0),
      0,
    );
    let failed = 0;
    for (const entry of jobs) {
      update(entry.key, { outcome: { kind: 'working' } });
    }
    await Promise.all(
      jobs.map(async (entry, at) => {
        try {
          const output = await convertImageFile(
            pool(),
            entry.file,
            chosen,
            entry.key === compared ? PREVIEW_SIDE : null,
            {
              signal: own.signal,
              onProgress: (done) => {
                steps[at] = done;
                completed = steps.reduce((sum, step) => sum + step, 0);
              },
            },
          );
          await presses.released();
          if (own.signal.aborted || settingsKey !== key) {
            return;
          }
          if (!output.ok) {
            failed += 1;
            update(entry.key, { outcome: { kind: 'failed', issue: output.issue } });
          } else if (bytes + output.blob.size > MAX_OUTPUT_BYTES) {
            failed += 1;
            update(entry.key, { outcome: { kind: 'failed', issue: 'results-too-large' } });
          } else {
            bytes += output.blob.size;
            accept(entry.key, output);
            if (entry.key === compared) {
              compare = comparisonOf(entry.key, output);
            }
          }
        } catch (failure: unknown) {
          if (!isAbort(failure) && !own.signal.aborted) {
            failed += 1;
            update(entry.key, { outcome: { kind: 'failed', issue: 'failed' } });
          }
        }
      }),
    );
    // A file that did not finish (cancelled, or the settings changed) has no outcome.
    entries = entries.map((entry) =>
      entry.outcome.kind === 'working' ? { ...entry, outcome: { kind: 'none' } } : entry,
    );
    working = false;
    if (own.signal.aborted) {
      status = t('imgconv.cancelled');
    } else if (settingsKey === key) {
      report(failed);
    }
    void focusFirst(START, PICK);
  }

  /** Says how the batch ended: how many pictures were converted, what they weighed before and after, and how many could not be converted. */
  function report(failed: number): void {
    const finished = doneEntries;
    const parts = [
      t('imgconv.done', {
        count: finished.length,
        before: formatBytes(
          finished.reduce((sum, { entry }) => sum + entry.file.size, 0),
          i18n.locale,
        ),
        after: formatBytes(
          finished.reduce((sum, { done }) => sum + done.size, 0),
          i18n.locale,
        ),
      }),
    ];
    if (keeping && finished.length > 0) {
      const count = finished.filter(({ done }) => Object.keys(done.kept).length > 0).length;
      parts.push(count > 0 ? t('imgconv.done.kept', { count }) : t('imgconv.done.keptNone'));
    }
    if (failed > 0) {
      parts.push(t('imgconv.done.failed', { count: failed }));
    }
    status = parts.join(' ');
  }

  function cancel(): void {
    controller?.abort();
  }
</script>

<ToolFrame id="image-convert">
  <FileDrop
    mode="dispatch"
    multiple
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('imgconv.drop')}
    buttonLabel={t('imgconv.dropButton')}
    accept={ACCEPT}
    disabled={working}
    {onfiles}
    {onreject}
  />

  {#if entries.length > 0}
    <ul class="files" aria-label={t('imgconv.list')}>
      {#each entries as entry (entry.key)}
        <li>
          <span class="file-name">{entry.file.name}</span>
          <span class="meta">
            {#if entry.state === 'reading'}
              {t('imgconv.reading')}
            {:else if entry.state === 'failed' && entry.issue !== undefined}
              <span class="problem">{convertIssueText(entry.issue, entry.file.name)}</span>
            {:else if entry.outcome.kind === 'done'}
              {t('imgconv.status.done', {
                before: formatBytes(entry.file.size, i18n.locale),
                after: formatBytes(entry.outcome.done.size, i18n.locale),
                change: changeText(entry.file.size, entry.outcome.done.size),
              })}
            {:else if entry.outcome.kind === 'failed'}
              <span class="problem">{convertIssueText(entry.outcome.issue, entry.file.name)}</span>
            {:else if entry.outcome.kind === 'working'}
              {t('imgconv.status.working')}
            {:else}
              {t('imgconv.meta', {
                width: entry.width,
                height: entry.height,
                size: formatBytes(entry.file.size, i18n.locale),
              })}
            {/if}
          </span>
          {#if entry.outcome.kind === 'done'}
            {@const name =
              names[doneEntries.findIndex((item) => item.entry.key === entry.key)] ?? ''}
            <Button
              variant="secondary"
              size="sm"
              href={entry.outcome.done.url}
              download={name}
              aria-label={t('imgconv.download', { name })}
            >
              {t('pdf.action.download')}
            </Button>
          {/if}
          <Button
            variant="secondary"
            size="sm"
            disabled={working}
            data-remove
            aria-label={t('imgconv.removeLabel', { name: entry.file.name })}
            onclick={() => {
              remove(entry);
            }}
          >
            {t('imgconv.remove')}
          </Button>
          {#if entry.outcome.kind === 'done' && keeping}
            <p class="kept">{keptText(keep, entry.outcome.done.kept)}</p>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if zip !== undefined}
    <div>
      <Button href={zip.url} download={zip.name}>
        {t('imgconv.zip', { size: formatBytes(zip.size, i18n.locale) })}
      </Button>
    </div>
  {/if}

  {#if focus !== undefined}
    <section class="group">
      <h2 class="sub">{t('imgconv.compare')}</h2>
      {#if readyEntries.length > 1}
        <Select
          label={t('imgconv.compare.file')}
          options={focusOptions}
          value={String(focus.key)}
          onchange={(event) => {
            focusValue = event.currentTarget.value;
          }}
        />
      {/if}
      {#if compare.state === 'failed'}
        <p class="problem">{t('imgconv.compare.failed')}</p>
      {:else if compare.state === 'unavailable'}
        <p class="hint">{t('imgconv.compare.unavailable')}</p>
      {:else}
        <SegmentedControl label={t('imgconv.view')} options={viewOptions} bind:value={view} />
        {#if compare.state === 'ready' && shown !== undefined && focusDone !== undefined}
          <div
            class="stage"
            style:max-width={pixels(shown.width)}
            style:aspect-ratio="{shown.width} / {shown.height}"
            role="img"
            aria-label={shownAlt}
          >
            <canvas bind:this={canvas} class="picture"></canvas>
          </div>
          <p class="hint">{sizesText(focus, focusDone)}</p>
          <p class="hint">
            {compare.comparison.psnr === null
              ? t('imgconv.compare.identical')
              : psnrText(compare.comparison.psnr)}
          </p>
        {:else if stage !== undefined}
          <!-- The same boxes and lines as the finished comparison, so nothing below moves when it arrives. -->
          <div
            class="stage"
            style:max-width={pixels(stage.width)}
            style:aspect-ratio="{stage.width} / {stage.height}"
          ></div>
          <p class="hint">{t('imgconv.compare.drawing')}</p>
          <p class="hint held" aria-hidden="true">{psnrText(40)}</p>
        {/if}
        {#if view === 'difference'}
          <p class="hint">{t('imgconv.compare.gain', { gain: DIFFERENCE_GAIN })}</p>
        {/if}
        <p class="hint">{t('imgconv.compare.live')}</p>
        {#if focusDone !== undefined && focusDone.size > focus.file.size}
          <p class="problem">{t('imgconv.compare.larger')}</p>
        {/if}
      {/if}
    </section>
  {/if}

  <section class="group">
    <h2 class="sub">{t('imgconv.output')}</h2>
    <div class="options">
      <Select
        label={t('imgconv.format')}
        options={formatOptions}
        bind:value={format}
        disabled={working}
      />
      {#if lossy}
        <Slider
          label={t('imgconv.quality')}
          hint={t('imgconv.qualityHint')}
          min={1}
          max={100}
          step={1}
          showValue
          disabled={working}
          bind:value={quality}
        />
      {/if}
      {#if pngResult}
        <Checkbox
          label={t('imgconv.optimise')}
          hint={t('imgconv.optimiseHint', {
            size: formatBytes(OPTIMISER_DOWNLOAD_BYTES, i18n.locale),
          })}
          disabled={working}
          bind:checked={optimisePng}
        />
      {/if}
      {#if avifResult}
        <p class="hint">
          {t('imgconv.avifNote', {
            size: formatBytes(AVIF_DOWNLOAD_BYTES, i18n.locale),
            max: MAX_AVIF_PIXELS / 1_000_000,
          })}
        </p>
      {/if}
      {#if format === 'jpeg'}
        <p class="hint">{t('imgconv.jpegNote')}</p>
      {/if}
    </div>
  </section>

  <section class="group">
    <h2 class="sub">{t('imgconv.privacy')}</h2>
    <div class="options">
      <p class="hint">{t('imgconv.privacy.text')}</p>
      <fieldset class="keep" aria-describedby="imgconv-keep-hint">
        <legend>{t('imgconv.keep')}</legend>
        <Checkbox label={t('imgconv.keep.author')} disabled={working} bind:checked={keepAuthor} />
        <Checkbox
          label={t('imgconv.keep.copyright')}
          disabled={working}
          bind:checked={keepCopyright}
        />
      </fieldset>
      <p class="hint" id="imgconv-keep-hint">
        {t('imgconv.keep.hint', { max: MAX_CREDIT_CHARS })}
      </p>
      <p class="hint">{t('imgconv.privacy.colour')}</p>
    </div>
  </section>

  <div class="actions">
    <Button data-action="start" disabled={!canStart} onclick={() => void convertAll()}>
      {t('imgconv.start')}
    </Button>
    <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
      {t('pdf.action.cancel')}
    </Button>
    <Button variant="secondary" disabled={entries.length === 0 || working} onclick={clear}>
      {t('imgconv.clear')}
    </Button>
  </div>
  {#if readyEntries.length < 1 && !working && !reading}
    <p class="hint">{t('imgconv.needOne')}</p>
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

  .stage {
    position: relative;
    overflow: hidden;
    width: 100%;
    background: var(--k-bg-stage);
    line-height: 0;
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

  .held {
    visibility: hidden;
  }

  .kept {
    flex: 1 0 100%;
    margin: 0;
    overflow-wrap: anywhere;
    color: var(--k-fg-muted);
  }

  .keep {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    margin: 0;
    padding: 0;
    border: 0;
  }

  .keep legend {
    padding: 0;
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
