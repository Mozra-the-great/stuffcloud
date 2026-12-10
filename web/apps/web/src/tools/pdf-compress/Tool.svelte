<script lang="ts">
  import { Button, FileDrop, Progress, RadioGroup } from '@mozra-the-great/kern';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/pdf-compress.ts';
  import { CANCEL, focusFirst, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { failureText, isAbort, issueText } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { compressFile, surveyFile, type CompressRunner } from './client.ts';
  import { compressedName } from './names.ts';
  import { createCompressPool } from './pool.ts';
  import { DEFAULT_PRESET, isPresetId, PRESET_IDS, PRESETS, type PresetId } from './presets.ts';
  import type { Report, Survey } from './types.ts';

  interface Result {
    readonly url: string;
    readonly name: string;
    readonly size: number;
    readonly report: Report;
  }

  /** The texts of each preset, spelled out so that the check for unused catalogue keys sees them. */
  const PRESET_TEXTS = {
    low: { label: 'pdfcomp.preset.low', hint: 'pdfcomp.preset.low.hint' },
    medium: { label: 'pdfcomp.preset.medium', hint: 'pdfcomp.preset.medium.hint' },
    high: { label: 'pdfcomp.preset.high', hint: 'pdfcomp.preset.high.hint' },
  } as const satisfies Record<PresetId, { label: MessageKey; hint: MessageKey }>;

  let runner: CompressRunner | undefined;
  let controller: AbortController | undefined;
  /** Counts the files the visitor chose, so the answer for an earlier one is ignored. */
  let opened = 0;

  let file = $state.raw<File | undefined>();
  let survey = $state.raw<Survey | undefined>();
  let preset = $state<PresetId>(DEFAULT_PRESET);
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  let result = $state.raw<Result | undefined>();
  /** What a compression that made no gain did to the pictures (the file is not offered then). */
  let noGain = $state.raw<Report | undefined>();
  let status = $state('');
  let error = $state('');

  const presetOptions = $derived(
    PRESET_IDS.map((id) => ({
      value: id,
      label: t(PRESET_TEXTS[id].label),
      hint: t(PRESET_TEXTS[id].hint, { dpi: PRESETS[id].dpi, quality: PRESETS[id].quality }),
      disabled: working,
    })),
  );
  const report = $derived(result?.report ?? noGain);

  $effect(() => {
    runner = createCompressPool();
    return () => {
      controller?.abort();
      forgetResult();
      runner?.terminate();
      runner = undefined;
    };
  });

  function pool(): CompressRunner {
    if (runner === undefined) {
      throw new Error('the tool has no worker pool');
    }
    return runner;
  }

  function forgetResult(): void {
    if (result !== undefined) {
      URL.revokeObjectURL(result.url);
      result = undefined;
    }
    noGain = undefined;
  }

  async function onfiles(files: File[]): Promise<void> {
    // The drop zone of this tool takes one file; if it ever gave more, the first one is used.
    const chosen = files[0];
    if (chosen === undefined) {
      return;
    }
    opened += 1;
    const mine = opened;
    forgetResult();
    error = '';
    file = chosen;
    survey = undefined;
    status = t('pdfcomp.reading', { name: chosen.name });
    try {
      const output = await surveyFile(pool(), chosen);
      if (mine !== opened) {
        return;
      }
      if (!output.ok) {
        file = undefined;
        status = '';
        error = issueText(output.issue, chosen.name);
        return;
      }
      survey = output.survey;
      const openedText = t('pdfcomp.opened', { name: chosen.name, count: output.survey.pageCount });
      // A signature does not survive a copy: said in the status line, where a screen reader hears it.
      status = output.survey.signed ? `${openedText} ${t('pdfcomp.signed')}` : openedText;
    } catch (failure: unknown) {
      if (mine === opened && !isAbort(failure)) {
        file = undefined;
        status = '';
        error = failureText();
      }
    }
  }

  function onreject(files: File[]): void {
    error = t('pdf.drop.notPdf', { count: files.length });
  }

  function onpreset(value: string): void {
    if (isPresetId(value)) {
      preset = value;
    }
    forgetResult();
    error = '';
    status = '';
  }

  async function start(): Promise<void> {
    const source = file;
    if (source === undefined || survey === undefined || working) {
      return;
    }
    forgetResult();
    error = '';
    status = t('pdfcomp.working');
    completed = 0;
    total = 1;
    working = true;
    controller = new AbortController();
    const { signal } = controller;
    void focusFirst(CANCEL);
    try {
      const output = await compressFile(pool(), source, preset, {
        signal,
        onProgress: (done, steps) => {
          completed = done;
          total = steps;
        },
      });
      if (!output.ok) {
        status = '';
        error = issueText(output.issue, source.name);
        return;
      }
      const name = compressedName(source.name);
      const blob = new Blob([output.bytes], { type: 'application/pdf' });
      if (blob.size >= source.size) {
        noGain = output.report;
        status = t('pdfcomp.noGain', {
          name: source.name,
          before: formatBytes(source.size, i18n.locale),
          after: formatBytes(blob.size, i18n.locale),
        });
        return;
      }
      result = {
        url: URL.createObjectURL(blob),
        name,
        size: blob.size,
        report: output.report,
      };
      status = t('pdfcomp.done', {
        name,
        before: formatBytes(source.size, i18n.locale),
        after: formatBytes(blob.size, i18n.locale),
        percent: Math.round((1 - blob.size / source.size) * 100),
      });
    } catch (failure: unknown) {
      if (isAbort(failure) || signal.aborted) {
        status = t('pdfcomp.cancelled');
      } else {
        status = '';
        error = failureText();
      }
    } finally {
      working = false;
      void focusFirst(START);
    }
  }

  function cancel(): void {
    controller?.abort();
  }
</script>

<ToolFrame id="pdf-compress">
  <FileDrop
    mode="dispatch"
    rejectMessages={false}
    statusLabel=""
    dropLabel={t('pdf.drop.one')}
    buttonLabel={t('pdf.drop.oneButton')}
    accept=".pdf,application/pdf"
    multiple={false}
    disabled={working}
    onfiles={(files: File[]) => void onfiles(files)}
    {onreject}
  />

  {#if file !== undefined && survey !== undefined}
    <p class="file">
      <strong>{file.name}</strong>
      <span class="meta">
        {t('pdf.file.meta', { count: survey.pageCount, size: formatBytes(file.size, i18n.locale) })}
      </span>
    </p>

    <p class="hint">
      {survey.readable > 0
        ? t('pdfcomp.survey.some', {
            count: survey.readable,
            size: formatBytes(survey.readableBytes, i18n.locale),
          })
        : t('pdfcomp.survey.none')}
    </p>
    {#if survey.signed}
      <p class="problem">{t('pdfcomp.signed')}</p>
    {/if}

    <div class="options">
      <RadioGroup
        label={t('pdfcomp.preset')}
        options={presetOptions}
        value={preset}
        onchange={onpreset}
      />
      <p class="hint">{t('pdfcomp.how')}</p>
    </div>

    <div class="actions">
      <Button data-action="start" disabled={working} onclick={() => void start()}>
        {t('pdfcomp.start')}
      </Button>
      <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
        {t('pdf.action.cancel')}
      </Button>
    </div>
  {/if}

  {#if working}
    <Progress
      hideLabel
      label={t('pdf.progress')}
      value={completed}
      max={total}
      valueText={t('pdf.progress.steps', { completed: Math.floor(completed), total })}
    />
  {/if}

  <LiveStatus {status} {error} />

  {#if report !== undefined}
    <!-- No `aria-labelledby` on the section: axe crashes Firefox on a section that carries it (e2e/README.md). -->
    <section class="results">
      <h2 class="sub">{t('pdfcomp.result')}</h2>
      {#if result !== undefined}
        <p class="file">
          <span class="file-name">{result.name}</span>
          <span class="meta">{formatBytes(result.size, i18n.locale)}</span>
          <Button
            href={result.url}
            download={result.name}
            aria-label={t('pdfcomp.downloadFile', { name: result.name })}
          >
            {t('pdf.action.download')}
          </Button>
        </p>
      {/if}
      <h3 class="subsub">{t('pdfcomp.report')}</h3>
      <ul class="plain">
        {#if report.pictures === 0}
          <li>{t('pdfcomp.report.none')}</li>
        {/if}
        {#if report.recompressed > 0}
          <li>
            {t('pdfcomp.report.recompressed', {
              count: report.recompressed,
              before: formatBytes(report.picturesBefore, i18n.locale),
              after: formatBytes(report.picturesAfter, i18n.locale),
            })}
          </li>
        {/if}
        {#if report.kept > 0}
          <li>{t('pdfcomp.report.kept', { count: report.kept })}</li>
        {/if}
        {#if report.untouched > 0}
          <li>{t('pdfcomp.report.untouched', { count: report.untouched })}</li>
        {/if}
      </ul>
    </section>
  {/if}
</ToolFrame>

<style>
  .file {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
    align-items: baseline;
    margin: 0;
    overflow-wrap: anywhere;
  }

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

  .hint {
    margin: 0;
    max-width: 48rem;
    color: var(--k-fg-muted);
  }

  .problem {
    margin: 0;
    color: var(--k-danger);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .results {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
  }

  .plain {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .sub {
    margin: 0;
    font-size: 20px;
    font-weight: 500;
  }

  .subsub {
    margin: 0;
    font-size: 16px;
    font-weight: 500;
  }

  .file-name {
    flex: 1 1 12rem;
  }
</style>
