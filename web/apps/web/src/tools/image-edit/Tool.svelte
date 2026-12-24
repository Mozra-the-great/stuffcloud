<script lang="ts">
  import {
    Button,
    centredRatioRect,
    Checkbox,
    clampRect,
    FileDrop,
    NumberInput,
    Progress,
    Select,
    SelectionFrame,
    setSide,
    Slider,
    wholeRect,
    type SelectionRect,
  } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/image-edit.ts';
  import {
    DEFAULT_QUALITY,
    FORMAT_INFO,
    OUTPUT_FORMATS,
    sameFormat,
  } from '../../images/formats.ts';
  import type { ImageFormat } from '../../images/sniff.ts';
  import {
    fitsTotalBytes,
    MAX_FILE_BYTES,
    MAX_FILES,
    MAX_OUTPUT_BYTES,
    MAX_PIXELS,
    MAX_SIDE,
    MAX_TOTAL_BYTES,
    PREVIEW_SIDE,
  } from '../../images/limits.ts';
  import { previewSize } from '../../images/header.ts';
  import { uniqueNames } from '../../images/names.ts';
  import { paintRaster } from '../../images/paint.ts';
  import type { Raster } from '../../images/raster.ts';
  import { CANCEL, focusFirst, PICK, START } from '../../pdf/focus.ts';

  /** The Remove buttons of the list (`data-remove`). */
  const REMOVE = '[data-remove]';
  import { formatBytes } from '../../pdf/format.ts';
  import { isAbort } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { buildZip, ZipLimitError } from '../../pdf/zip.ts';
  import { editImageFile, inspectImageFile, previewImageFile, type EditRunner } from './client.ts';
  import {
    CROP_PRESETS,
    flip,
    isUnchanged,
    orientedSize,
    ratioOf,
    rotate,
    UNCHANGED,
    type CropPreset,
    type Orientation,
  } from './geometry.ts';
  import { turnStatus } from './announce.ts';
  import { createGate, PIXELS_AT_ONCE } from './gate.ts';
  import { editIssueText } from './issues.ts';
  import { MAX_PERCENT } from './limits.ts';
  import { editedName, ZIP_NAME } from './names.ts';
  import { editPixels, fitsResult, isResizeReady, resultSize } from './plan.ts';
  import { createEditPool } from './pool.ts';
  import { frameTakesPointer, hovers, watchTouchScreen } from './pointer.ts';
  import { transformRaster } from './transform.ts';
  import type { CropSetting, EditIssue, EditOutput, EditSettings, ResizeSetting } from './types.ts';

  interface Entry {
    /** Stays with the file while the list changes. */
    readonly key: number;
    readonly file: File;
    readonly state: 'reading' | 'ready' | 'failed';
    /** Pixels as the picture is shown (a JPEG stored sideways is turned). */
    readonly width: number;
    readonly height: number;
    /** What the file is (its header says), once it is read. */
    readonly kind: ImageFormat | undefined;
    readonly issue: EditIssue | undefined;
  }

  interface Result {
    readonly name: string;
    readonly url: string;
    readonly size: number;
    readonly width: number;
    readonly height: number;
    readonly blob: Blob;
    readonly crc32: number;
  }

  type Preview =
    | { readonly kind: 'none' }
    | { readonly kind: 'loading' | 'failed'; readonly key: number }
    | { readonly kind: 'ready'; readonly key: number; readonly raster: Raster };

  /** What stopped a job that the visitor did not stop. */
  interface Stop {
    readonly name: string;
    readonly issue: EditIssue | 'results-too-large';
  }

  /** Files of this kind can be picked; the worker looks at the bytes, not at this list. */
  const ACCEPT =
    '.jpg,.jpeg,.png,.webp,.gif,.bmp,image/jpeg,image/png,image/webp,image/gif,image/bmp';

  const PRESET_LABELS: Readonly<Record<CropPreset, MessageKey>> = {
    free: 'imgedit.crop.free',
    original: 'imgedit.crop.original',
    '1:1': 'imgedit.crop.r1x1',
    '4:3': 'imgedit.crop.r4x3',
    '3:2': 'imgedit.crop.r3x2',
    '16:9': 'imgedit.crop.r16x9',
  };

  const FORMAT_LABELS: Readonly<Record<'png' | 'jpeg' | 'webp', MessageKey>> = {
    png: 'imgedit.format.png',
    jpeg: 'imgedit.format.jpeg',
    webp: 'imgedit.format.webp',
  };

  let runner: EditRunner | undefined;
  let controller: AbortController | undefined;
  let nextKey = 0;
  /** The settings and pictures the results on the page were made from. */
  let resultKey = '';

  const gate = createGate(PIXELS_AT_ONCE);
  let entries = $state<Entry[]>([]);
  let preview = $state<Preview>({ kind: 'none' });
  // `bind:this` gives `null` again when the canvas goes away (a picture removed).
  let canvas = $state<HTMLCanvasElement | null | undefined>();
  let orientation = $state<Orientation>(UNCHANGED);
  let preset = $state<CropPreset>('original');
  let rect = $state<SelectionRect | undefined>();
  let fieldX = $state<number | null>(null);
  let fieldY = $state<number | null>(null);
  let fieldWidth = $state<number | null>(null);
  let fieldHeight = $state<number | null>(null);
  let resizeMode = $state<'none' | 'pixels' | 'percent'>('none');
  let widthValue = $state<number | null>(null);
  let heightValue = $state<number | null>(null);
  let percentValue = $state<number | null>(100);
  let lock = $state(true);
  let format = $state<'same' | 'png' | 'jpeg' | 'webp'>('same');
  let quality = $state(DEFAULT_QUALITY);
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  // On a touch screen the frame lies still until the visitor asks to move it, so a swipe over the preview scrolls the page.
  let touchScreen = $state(false);
  let hovering = $state(false);
  let byTouch = $state(false);
  let results = $state<Result[]>([]);
  let zip = $state<{ url: string; name: string; size: number } | undefined>();
  let status = $state('');
  let error = $state('');

  const readyEntries = $derived(entries.filter((entry) => entry.state === 'ready'));
  const reading = $derived(entries.some((entry) => entry.state === 'reading'));
  const batch = $derived(readyEntries.length > 1);
  const current = $derived(readyEntries[0]);
  const currentKey = $derived(current?.key);
  const frame = $derived(
    current === undefined ? undefined : orientedSize(orientation, current.width, current.height),
  );
  const ratio = $derived(ratioOf(preset));
  // A mouse or a pen drags the frame at once; a finger only after the visitor chose it (a dragged frame captures the swipe).
  const frameEditable = $derived(!batch && frameTakesPointer({ touchScreen, hovering, byTouch }));
  // The quality counts for a lossy format: the chosen one, or for "same" the one of a picture that is a JPEG or a WebP.
  const lossy = $derived(
    format === 'same'
      ? readyEntries.some(
          (entry) => entry.kind !== undefined && FORMAT_INFO[sameFormat(entry.kind)].lossy,
        )
      : FORMAT_INFO[format].lossy,
  );

  /**
   * What kern's number field says by itself, and how it reads and shows numbers: in the language of the page, else it
   * would take the browser's (#474). kern fills in `{min}` and `{max}`.
   */
  const numberTexts = $derived({
    locale: i18n.locale,
    decrementLabel: t('imgedit.number.less'),
    incrementLabel: t('imgedit.number.more'),
    invalidText: t('imgedit.number.invalid'),
    minText: t('imgedit.number.min'),
    maxText: t('imgedit.number.max'),
  });

  const crop: CropSetting = $derived.by(() => {
    if (preset === 'original') {
      return { kind: 'none' };
    }
    if (batch) {
      return ratio === undefined ? { kind: 'none' } : { kind: 'ratio', ratio };
    }
    return rect === undefined ? { kind: 'none' } : { kind: 'rect', rect };
  });

  const resize: ResizeSetting = $derived.by(() => {
    if (resizeMode === 'percent') {
      return {
        mode: 'percent',
        percent: Math.min(MAX_PERCENT, Math.max(1, Math.round(percentValue ?? 100))),
      };
    }
    if (resizeMode === 'pixels') {
      return {
        mode: 'pixels',
        width: widthValue === null ? null : Math.max(1, Math.round(widthValue)),
        height: heightValue === null ? null : Math.max(1, Math.round(heightValue)),
        lock,
      };
    }
    return { mode: 'none' };
  });

  const settings: EditSettings = $derived({ orientation, crop, resize, format, quality });
  const resizeReady = $derived(isResizeReady(resize));
  const oversize = $derived(
    readyEntries.find((entry) => !fitsResult(resultSize(settings, entry.width, entry.height))),
  );
  const canStart = $derived(
    readyEntries.length >= 1 && !reading && !working && resizeReady && oversize === undefined,
  );
  // What a finished edit was made from: the settings and the pictures that went in, in order.
  const settingsKey = $derived(JSON.stringify([settings, readyEntries.map((entry) => entry.key)]));

  const resultLine = $derived.by(() => {
    if (current === undefined) {
      return '';
    }
    const size = resultSize(settings, current.width, current.height);
    return batch
      ? t('imgedit.resize.resultFor', { name: current.file.name, ...size })
      : t('imgedit.resize.result', size);
  });

  /** The frame drawn on the preview: the one the visitor moves, or for a batch the centred one each picture gets. */
  const area = $derived.by(() => {
    if (crop.kind === 'none' || frame === undefined) {
      return undefined;
    }
    return batch && ratio !== undefined ? centredRatioRect(frame.width, frame.height, ratio) : rect;
  });

  const presetOptions = $derived(
    CROP_PRESETS.map((value) => ({
      value,
      label: t(PRESET_LABELS[value]),
      disabled: value === 'free' && batch,
    })),
  );
  const resizeOptions = $derived([
    { value: 'none', label: t('imgedit.resize.none') },
    { value: 'pixels', label: t('imgedit.resize.pixels') },
    { value: 'percent', label: t('imgedit.resize.percent') },
  ]);
  const formatOptions = $derived([
    { value: 'same', label: t('imgedit.format.same') },
    ...OUTPUT_FORMATS.map((value) => ({ value, label: t(FORMAT_LABELS[value]) })),
  ]);

  // The picture of the preview as the visitor has turned it; the crop frame lies over it.
  const shown = $derived.by(() => {
    if (preview.kind !== 'ready') {
      return undefined;
    }
    const { width, height } = orientedSize(
      orientation,
      preview.raster.width,
      preview.raster.height,
    );
    return transformRaster(preview.raster, orientation, wholeRect(width, height));
  });

  /**
   * The size the preview is drawn at (never shown larger), known from the header: its place is kept while the
   * picture is drawn, so nothing below moves when it arrives and a button that is being pressed keeps its click.
   */
  const stage = $derived.by(() => {
    if (current === undefined) {
      return undefined;
    }
    const small = previewSize(current.width, current.height, PREVIEW_SIDE);
    return orientedSize(orientation, small.width, small.height);
  });
  const stageWidth = $derived(stage === undefined ? undefined : `${String(stage.width)}px`);

  $effect(() => {
    if (canvas instanceof HTMLCanvasElement && shown !== undefined) {
      paintRaster(canvas, shown);
    }
  });

  $effect(() =>
    watchTouchScreen((value) => {
      touchScreen = value;
    }),
  );

  $effect(() => () => {
    controller?.abort();
    forgetResults();
    runner?.terminate();
  });

  // The first picture of the list is the one the preview shows and the crop is drawn on.
  $effect(() => {
    const key = currentKey;
    untrack(() => {
      void showPreview(key);
    });
  });

  // A free crop is for one picture: a second one turns it into "no crop".
  $effect(() => {
    if (batch && preset === 'free') {
      untrack(() => {
        preset = 'original';
        resetCrop();
      });
    }
  });

  // The numeric fields show the rectangle.
  $effect(syncFields);

  // Finished results no longer match the page once the settings or the pictures change.
  $effect(() => {
    const key = settingsKey;
    untrack(() => {
      if (results.length > 0 && resultKey !== key) {
        forgetResults();
        status = t('imgedit.outdated');
      }
    });
  });

  function syncFields(): void {
    fieldX = rect?.x ?? null;
    fieldY = rect?.y ?? null;
    fieldWidth = rect?.width ?? null;
    fieldHeight = rect?.height ?? null;
  }

  /** Follows what is over the preview: the frame is ready before a mouse or a pen presses, and lies still for a finger. */
  function follow(event: PointerEvent): void {
    hovering = hovers(event);
  }

  function pool(): EditRunner {
    runner ??= createEditPool();
    return runner;
  }

  function forgetResults(): void {
    for (const result of results) {
      URL.revokeObjectURL(result.url);
    }
    results = [];
    if (zip !== undefined) {
      URL.revokeObjectURL(zip.url);
      zip = undefined;
    }
  }

  function update(key: number, patch: Partial<Entry>): void {
    entries = entries.map((entry) => (entry.key === key ? { ...entry, ...patch } : entry));
  }

  /** A file that cannot be used stays in the list with its reason, and the first one is announced. */
  function fail(entry: Entry, issue: EditIssue): void {
    if (!entries.some((candidate) => candidate.key === entry.key)) {
      // The picture was removed while it was being read.
      return;
    }
    update(entry.key, { state: 'failed', issue });
    if (error === '') {
      error = editIssueText(issue, entry.file.name);
    }
  }

  async function read(entry: Entry): Promise<void> {
    try {
      const output = await inspectImageFile(pool(), entry.file);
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

  async function showPreview(key: number | undefined): Promise<void> {
    resetCrop();
    const entry = entries.find((candidate) => candidate.key === key);
    if (entry === undefined) {
      preview = { kind: 'none' };
      return;
    }
    preview = { kind: 'loading', key: entry.key };
    try {
      const output = await gate.run(entry.width * entry.height, () =>
        previewImageFile(pool(), entry.file, PREVIEW_SIDE),
      );
      if (currentKey === entry.key) {
        preview = output.ok
          ? { kind: 'ready', key: entry.key, raster: output.raster }
          : { kind: 'failed', key: entry.key };
        // The browser turns a WebP or PNG that carries an orientation while it decodes, the header says nothing
        // of it: the size of the decoded picture is the one the frame and the fields count in.
        if (output.ok && (output.width !== entry.width || output.height !== entry.height)) {
          update(entry.key, { width: output.width, height: output.height });
          resetCrop();
        }
      }
    } catch {
      if (currentKey === entry.key) {
        preview = { kind: 'failed', key: entry.key };
      }
    }
  }

  /** The crop frame as the preset starts: the whole picture (free) or the largest one of its ratio in the middle. */
  function resetCrop(): void {
    if (frame === undefined || preset === 'original') {
      rect = undefined;
      return;
    }
    rect =
      ratio === undefined
        ? wholeRect(frame.width, frame.height)
        : centredRatioRect(frame.width, frame.height, ratio);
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
      });
      nextKey += 1;
    }
    entries = [...entries, ...added];
    for (const entry of added) {
      void read(entry);
    }
    if (added.length > 0) {
      status = t('imgedit.added', { count: added.length });
    }
    if (refused > 0) {
      error = t('imgedit.refused', {
        max: MAX_FILES,
        fileSize: formatBytes(MAX_FILE_BYTES, i18n.locale),
        size: formatBytes(MAX_TOTAL_BYTES, i18n.locale),
      });
    }
  }

  function onreject(files: File[]): void {
    error = t('imgedit.notImage', { count: files.length });
    rejectedNow = true;
    queueMicrotask(() => {
      rejectedNow = false;
    });
  }

  function remove(entry: Entry): void {
    forgetResults();
    entries = entries.filter((candidate) => candidate.key !== entry.key);
    error = '';
    status = t('imgedit.removed', { name: entry.file.name });
    // The button that was pressed is gone: the focus goes to the next picture's, or to the picker.
    void focusFirst(REMOVE, PICK);
  }

  function clear(): void {
    forgetResults();
    entries = [];
    error = '';
    status = t('imgedit.cleared');
    void focusFirst(PICK);
  }

  function turn(next: Orientation, text: string): void {
    orientation = next;
    resetCrop();
    status = text;
  }

  /** A turn or a flip: the action and where the picture stands now, so that pressing a button twice sounds different. */
  function move(next: Orientation, action: MessageKey): void {
    turn(next, turnStatus(action, next));
  }

  /** A preset was chosen: the frame and the fields appear or go, which is said once. */
  function choosePreset(): void {
    resetCrop();
    status = area === undefined ? t('imgedit.crop.none') : t('imgedit.crop.status', { ...area });
  }

  function announceCrop(at: SelectionRect): void {
    status = t('imgedit.crop.status', { ...at });
  }

  /** A field of the crop area was changed and committed: the frame follows, cut back to the picture. */
  function commitField(field: 'x' | 'y' | 'width' | 'height', typed: number | null): void {
    if (rect === undefined || frame === undefined) {
      return;
    }
    if (typed === null) {
      // An empty field has no meaning: the fields say what the frame is.
      rect = { ...rect };
      return;
    }
    rect =
      field === 'x' || field === 'y'
        ? clampRect({ ...rect, [field]: typed }, frame.width, frame.height)
        : setSide(rect, field, typed, frame.width, frame.height, ratio);
    announceCrop(rect);
  }

  async function apply(): Promise<void> {
    const jobs = readyEntries;
    const key = settingsKey;
    // A plain copy: the settings are reactive proxies, which a worker message cannot carry.
    const chosen = $state.snapshot(settings);
    forgetResults();
    error = '';
    status = t('imgedit.working');
    working = true;
    const steps = jobs.map(() => 0);
    completed = 0;
    total = jobs.length * 3;
    const own = new AbortController();
    controller = own;
    const { signal } = own;
    void focusFirst(CANCEL);
    let stopped: Stop | undefined;
    let bytes = 0;
    try {
      const finished = await Promise.all(
        jobs.map(async (entry, at) => {
          // Pictures that are large together are edited one after the other (`gate.ts`).
          const output = await gate.run(editPixels(chosen, entry.width, entry.height), () =>
            editImageFile(pool(), entry.file, chosen, {
              signal,
              onProgress: (done) => {
                steps[at] = done;
                completed = steps.reduce((sum, step) => sum + step, 0);
              },
            }),
          );
          if (stopped === undefined && !output.ok) {
            stopped = { name: entry.file.name, issue: output.issue };
            own.abort();
          } else if (stopped === undefined && output.ok) {
            bytes += output.blob.size;
            if (bytes > MAX_OUTPUT_BYTES) {
              stopped = { name: entry.file.name, issue: 'results-too-large' };
              own.abort();
            }
          }
          return { entry, output };
        }),
      );
      if (stopped !== undefined) {
        report(stopped);
      } else if (settingsKey !== key) {
        // The visitor changed the settings or the pictures while the work ran: the results are not theirs any more.
        status = t('imgedit.outdated');
      } else {
        show(finished, key);
      }
    } catch (failure: unknown) {
      if (stopped !== undefined) {
        report(stopped);
      } else if (isAbort(failure) || signal.aborted) {
        status = t('imgedit.cancelled');
      } else {
        status = '';
        forgetResults();
        error = t('imgedit.crashed');
      }
    } finally {
      working = false;
      void focusFirst(START, PICK);
    }
  }

  function report(stop: Stop): void {
    status = '';
    error =
      stop.issue === 'results-too-large'
        ? t('imgedit.issue.resultsTooLarge', { size: formatBytes(MAX_OUTPUT_BYTES, i18n.locale) })
        : editIssueText(stop.issue, stop.name);
  }

  /** Makes the downloads of the finished jobs (every one of them succeeded) and says so. */
  function show(finished: readonly { entry: Entry; output: EditOutput }[], key: string): void {
    const done = finished.flatMap(({ entry, output }) => (output.ok ? [{ entry, output }] : []));
    const names = uniqueNames(
      done.map(({ entry, output }) => editedName(entry.file.name, output.format)),
    );
    const made: Result[] = done.map(({ entry, output }, at) => ({
      name: names[at] ?? editedName(entry.file.name, output.format),
      url: URL.createObjectURL(output.blob),
      size: output.blob.size,
      width: output.width,
      height: output.height,
      blob: output.blob,
      crc32: output.crc32,
    }));
    results = made;
    resultKey = key;
    let note = '';
    if (made.length > 1) {
      try {
        const archive = buildZip(
          made.map((result) => ({
            name: result.name,
            data: result.blob,
            size: result.size,
            crc32: result.crc32,
          })),
        );
        zip = { url: URL.createObjectURL(archive), name: ZIP_NAME, size: archive.size };
      } catch (failure: unknown) {
        if (!(failure instanceof ZipLimitError)) {
          throw failure;
        }
        note = ` ${t('imgedit.noZip')}`;
      }
    }
    const size = formatBytes(
      made.reduce((sum, result) => sum + result.size, 0),
      i18n.locale,
    );
    status = `${t('imgedit.done', { count: made.length, size })}${note}`;
  }

  function cancel(): void {
    controller?.abort();
  }
</script>

<ToolFrame id="image-edit">
  <FileDrop
    mode="dispatch"
    multiple
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('imgedit.drop')}
    buttonLabel={t('imgedit.dropButton')}
    accept={ACCEPT}
    disabled={working}
    {onfiles}
    {onreject}
  />

  {#if entries.length > 0}
    <ul class="files" aria-label={t('imgedit.list')}>
      {#each entries as entry (entry.key)}
        <li>
          <span class="file-name">{entry.file.name}</span>
          <span class="meta">
            {#if entry.state === 'reading'}
              {t('imgedit.reading')}
            {:else if entry.state === 'failed' && entry.issue !== undefined}
              <span class="problem">{editIssueText(entry.issue, entry.file.name)}</span>
            {:else}
              {t('imgedit.meta', {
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
            data-remove
            aria-label={t('imgedit.removeLabel', { name: entry.file.name })}
            onclick={() => {
              remove(entry);
            }}
          >
            {t('imgedit.remove')}
          </Button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if current !== undefined && frame !== undefined}
    <section class="group">
      <div class="head">
        <h2 class="sub">{t('imgedit.preview')}</h2>
        {#if preview.kind === 'loading'}
          <p class="hint">{t('imgedit.preview.drawing')}</p>
        {/if}
      </div>
      {#if batch}
        <p class="hint">
          {t('imgedit.preview.batch', { name: current.file.name, count: readyEntries.length })}
        </p>
      {/if}
      {#if preview.kind === 'ready' && shown !== undefined}
        <div
          class="stage"
          style:max-width={stageWidth}
          role="img"
          aria-label={t('imgedit.preview.alt', {
            name: current.file.name,
            width: frame.width,
            height: frame.height,
          })}
          onpointerenter={follow}
          onpointermove={follow}
          onpointerleave={() => {
            hovering = false;
          }}
        >
          <canvas bind:this={canvas} class="picture"></canvas>
          {#if area !== undefined}
            <!-- Pointer only: the number fields below are the keyboard route (WCAG 2.5.7), so the frame has none of its own. -->
            <SelectionFrame
              rect={area}
              frameWidth={frame.width}
              frameHeight={frame.height}
              {ratio}
              editable={frameEditable}
              decorative
              onchange={(next: SelectionRect) => {
                rect = next;
              }}
              ondone={(next: SelectionRect) => {
                rect = next;
                announceCrop(next);
              }}
            />
          {/if}
        </div>
      {:else if preview.kind === 'failed'}
        <p class="problem">{t('imgedit.preview.failed')}</p>
      {:else if stage !== undefined}
        <div
          class="stage"
          style:max-width={stageWidth}
          style:aspect-ratio="{stage.width} / {stage.height}"
        ></div>
      {/if}
    </section>

    <section class="group">
      <h2 class="sub">{t('imgedit.turn')}</h2>
      <div class="actions">
        <Button
          variant="secondary"
          disabled={working}
          onclick={() => {
            move(rotate(orientation, 'anticlockwise'), 'imgedit.turned.left');
          }}
        >
          {t('imgedit.turnLeft')}
        </Button>
        <Button
          variant="secondary"
          disabled={working}
          onclick={() => {
            move(rotate(orientation, 'clockwise'), 'imgedit.turned.right');
          }}
        >
          {t('imgedit.turnRight')}
        </Button>
        <Button
          variant="secondary"
          disabled={working}
          onclick={() => {
            move(flip(orientation, 'horizontal'), 'imgedit.flipped.h');
          }}
        >
          {t('imgedit.flipH')}
        </Button>
        <Button
          variant="secondary"
          disabled={working}
          onclick={() => {
            move(flip(orientation, 'vertical'), 'imgedit.flipped.v');
          }}
        >
          {t('imgedit.flipV')}
        </Button>
        <Button
          variant="ghost"
          aria-disabled={isUnchanged(orientation)}
          disabled={working}
          onclick={() => {
            if (!isUnchanged(orientation)) {
              turn(UNCHANGED, t('imgedit.turned.reset'));
            }
          }}
        >
          {t('imgedit.turnReset')}
        </Button>
      </div>
    </section>

    <section class="group">
      <h2 class="sub">{t('imgedit.crop')}</h2>
      <div class="options">
        <Select
          label={t('imgedit.crop.preset')}
          options={presetOptions}
          bind:value={preset}
          disabled={working}
          onchange={choosePreset}
        />
        {#if batch}
          <p class="hint">{t('imgedit.crop.batchHint')}</p>
        {:else if preset !== 'original'}
          {#if touchScreen}
            <Checkbox
              label={t('imgedit.crop.touch')}
              hint={t('imgedit.crop.touchHint')}
              disabled={working}
              bind:checked={byTouch}
            />
          {:else}
            <p class="hint">{t('imgedit.crop.hint')}</p>
          {/if}
        {/if}
        {#if !batch && rect !== undefined}
          <!-- A field left empty shows the rectangle again once the focus leaves the group. -->
          <div
            class="fields"
            role="group"
            aria-label={t('imgedit.crop.area')}
            onfocusout={syncFields}
          >
            <NumberInput
              {...numberTexts}
              label={t('imgedit.crop.x')}
              min={0}
              max={frame.width - rect.width}
              disabled={working}
              bind:value={fieldX}
              onchange={(value) => {
                commitField('x', value);
              }}
            />
            <NumberInput
              {...numberTexts}
              label={t('imgedit.crop.y')}
              min={0}
              max={frame.height - rect.height}
              disabled={working}
              bind:value={fieldY}
              onchange={(value) => {
                commitField('y', value);
              }}
            />
            <NumberInput
              {...numberTexts}
              label={t('imgedit.crop.width')}
              min={1}
              max={frame.width}
              disabled={working}
              bind:value={fieldWidth}
              onchange={(value) => {
                commitField('width', value);
              }}
            />
            <NumberInput
              {...numberTexts}
              label={t('imgedit.crop.height')}
              min={1}
              max={frame.height}
              disabled={working}
              bind:value={fieldHeight}
              onchange={(value) => {
                commitField('height', value);
              }}
            />
          </div>
        {/if}
      </div>
    </section>

    <section class="group">
      <h2 class="sub">{t('imgedit.resize')}</h2>
      <div class="options">
        <Select
          label={t('imgedit.resize.mode')}
          options={resizeOptions}
          bind:value={resizeMode}
          disabled={working}
        />
        {#if resizeMode === 'pixels'}
          <div class="fields" role="group" aria-label={t('imgedit.resize.sides')}>
            <NumberInput
              {...numberTexts}
              label={t('imgedit.resize.width')}
              min={1}
              max={MAX_SIDE}
              disabled={working}
              bind:value={widthValue}
            />
            <NumberInput
              {...numberTexts}
              label={t('imgedit.resize.height')}
              min={1}
              max={MAX_SIDE}
              disabled={working}
              bind:value={heightValue}
            />
          </div>
          <Checkbox
            label={t('imgedit.resize.lock')}
            hint={t('imgedit.resize.lockHint')}
            disabled={working}
            bind:checked={lock}
          />
          {#if !resizeReady}
            <p class="problem">{t('imgedit.resize.needSide')}</p>
          {/if}
        {:else if resizeMode === 'percent'}
          <NumberInput
            {...numberTexts}
            label={t('imgedit.resize.percentLabel')}
            hint={t('imgedit.resize.percentHint', { max: MAX_PERCENT })}
            min={1}
            max={MAX_PERCENT}
            disabled={working}
            bind:value={percentValue}
          />
        {/if}
        {#if oversize !== undefined}
          <p class="problem">
            {t('imgedit.resize.tooBig', { max: MAX_PIXELS / 1_000_000, side: MAX_SIDE })}
          </p>
        {:else}
          <p class="hint">{resultLine}</p>
        {/if}
      </div>
    </section>

    <section class="group">
      <h2 class="sub">{t('imgedit.save')}</h2>
      <div class="options">
        <Select
          label={t('imgedit.format')}
          options={formatOptions}
          bind:value={format}
          disabled={working}
        />
        {#if lossy}
          <Slider
            label={t('imgedit.quality')}
            hint={t('imgedit.qualityHint')}
            min={1}
            max={100}
            step={1}
            showValue
            disabled={working}
            bind:value={quality}
          />
        {/if}
        {#if format === 'jpeg'}
          <p class="hint">{t('imgedit.jpegNote')}</p>
        {/if}
      </div>
    </section>
  {/if}

  <div class="actions">
    <Button data-action="start" disabled={!canStart} onclick={() => void apply()}>
      {t('imgedit.start')}
    </Button>
    <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
      {t('pdf.action.cancel')}
    </Button>
    <Button variant="secondary" disabled={entries.length === 0 || working} onclick={clear}>
      {t('imgedit.clear')}
    </Button>
  </div>
  {#if readyEntries.length < 1 && !working && !reading && results.length === 0}
    <p class="hint">{t('imgedit.needOne')}</p>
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

  {#if results.length > 0}
    <section class="group">
      <h2 class="sub">{t('imgedit.results')}</h2>
      {#if zip !== undefined}
        <div>
          <Button href={zip.url} download={zip.name}>
            {t('imgedit.zip', { size: formatBytes(zip.size, i18n.locale) })}
          </Button>
        </div>
      {/if}
      <ul class="files" aria-label={t('imgedit.results')}>
        {#each results as result (result.url)}
          <li>
            <span class="file-name">{result.name}</span>
            <span class="meta">
              {t('imgedit.meta', {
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
              aria-label={t('imgedit.download', { name: result.name })}
            >
              {t('pdf.action.download')}
            </Button>
          </li>
        {/each}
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

  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
    gap: var(--k-space-3);
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
  }

  .head {
    display: flex;
    align-items: baseline;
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
