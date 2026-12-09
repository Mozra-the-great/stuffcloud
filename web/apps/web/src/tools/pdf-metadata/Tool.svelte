<script lang="ts">
  import { Button, FileDrop, Input, RadioGroup } from '@mozra-the-great/kern';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t, type MessageKey } from '../../i18n/tools/pdf-metadata.ts';
  import { CANCEL, focusFirst, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { failureText, isAbort, issueText } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { editFile, readFile, stripFile, type MetadataRunner } from './client.ts';
  import { cleanName, editedName } from './names.ts';
  import { createMetadataPool } from './pool.ts';
  import { FIELD_NAMES, MAX_FIELD_CHARS, type Fields, type Report } from './types.ts';
  import { MAX_XMP_PROPERTIES } from './xmp.ts';

  type Mode = 'edit' | 'strip';

  const LABELS: Readonly<Record<keyof Fields, MessageKey>> = {
    title: 'pdfmeta.field.title',
    author: 'pdfmeta.field.author',
    subject: 'pdfmeta.field.subject',
    keywords: 'pdfmeta.field.keywords',
    creator: 'pdfmeta.field.creator',
    producer: 'pdfmeta.field.producer',
  };

  const HINTS: Readonly<Partial<Record<keyof Fields, MessageKey>>> = {
    creator: 'pdfmeta.field.creatorHint',
    producer: 'pdfmeta.field.producerHint',
  };

  interface Result {
    readonly url: string;
    readonly name: string;
    readonly size: number;
  }

  let runner: MetadataRunner | undefined;
  let controller: AbortController | undefined;
  /** Counts the files the visitor chose, so the answer for an earlier one is ignored. */
  let opened = 0;

  let file = $state.raw<File | undefined>();
  let report = $state.raw<Report | undefined>();
  let mode = $state<Mode>('edit');
  let values = $state<Fields>(emptyFields());
  let working = $state(false);
  let result = $state.raw<Result | undefined>();
  let status = $state('');
  let error = $state('');

  const changed = $derived(
    report !== undefined && FIELD_NAMES.some((name) => values[name] !== report?.fields[name]),
  );
  const canStart = $derived(report !== undefined && !working && (mode === 'strip' || changed));
  const modeOptions = $derived([
    { value: 'edit', label: t('pdfmeta.mode.edit') },
    { value: 'strip', label: t('pdfmeta.mode.strip') },
  ]);

  $effect(() => {
    runner = createMetadataPool();
    return () => {
      controller?.abort();
      forgetResult();
      runner?.terminate();
      runner = undefined;
    };
  });

  function emptyFields(): Fields {
    return { title: '', author: '', subject: '', keywords: '', creator: '', producer: '' };
  }

  function pool(): MetadataRunner {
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
  }

  function label(name: keyof Fields): string {
    return t(LABELS[name]);
  }

  function hint(name: keyof Fields): string {
    const key = HINTS[name];
    return key === undefined ? '' : t(key);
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
    report = undefined;
    status = t('pdfmeta.reading', { name: chosen.name });
    try {
      const output = await readFile(pool(), chosen);
      if (mine !== opened) {
        return;
      }
      if (!output.ok) {
        file = undefined;
        status = '';
        error = issueText(output.issue, chosen.name);
        return;
      }
      report = output.report;
      values = { ...output.report.fields };
      mode = 'edit';
      const openedText = t('pdfmeta.opened', { name: chosen.name, count: output.report.pageCount });
      // A signature does not survive a copy: said in the status line, where a screen reader hears it.
      status = output.report.signed ? `${openedText} ${t('pdfmeta.signed')}` : openedText;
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

  function onmode(value: string): void {
    mode = value === 'strip' ? 'strip' : 'edit';
    forgetResult();
    error = '';
    status = '';
  }

  async function start(): Promise<void> {
    const source = file;
    if (source === undefined || !canStart) {
      return;
    }
    const editing = mode === 'edit';
    forgetResult();
    error = '';
    status = t(editing ? 'pdfmeta.working.edit' : 'pdfmeta.working.strip');
    working = true;
    controller = new AbortController();
    const { signal } = controller;
    void focusFirst(CANCEL);
    try {
      const output = editing
        ? await editFile(pool(), source, { ...values }, { signal })
        : await stripFile(pool(), source, { signal });
      if (!output.ok) {
        status = '';
        error = issueText(output.issue, source.name);
        return;
      }
      const name = editing ? editedName(source.name) : cleanName(source.name);
      const blob = new Blob([output.bytes], { type: 'application/pdf' });
      result = { url: URL.createObjectURL(blob), name, size: blob.size };
      status = t(editing ? 'pdfmeta.done.edit' : 'pdfmeta.done.strip', {
        name,
        size: formatBytes(blob.size, i18n.locale),
      });
    } catch (failure: unknown) {
      if (isAbort(failure) || signal.aborted) {
        status = t('pdfmeta.cancelled');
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

<ToolFrame id="pdf-metadata">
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

  {#if file !== undefined && report !== undefined}
    <p class="file">
      <strong>{file.name}</strong>
      <span class="meta">
        {t('pdf.file.meta', { count: report.pageCount, size: formatBytes(file.size, i18n.locale) })}
      </span>
    </p>

    <section class="summary">
      <h2 class="sub">{t('pdfmeta.summary')}</h2>
      <dl class="facts">
        {#if report.created !== undefined}
          <div>
            <dt>{t('pdfmeta.created')}</dt>
            <dd>{report.created.text}</dd>
          </div>
        {/if}
        {#if report.modified !== undefined}
          <div>
            <dt>{t('pdfmeta.modified')}</dt>
            <dd>{report.modified.text}</dd>
          </div>
        {/if}
        {#if report.other.length > 0}
          <div>
            <dt>{t('pdfmeta.other')}</dt>
            <dd>
              <ul class="plain">
                {#each report.other as entry (entry.key)}
                  <li>{t('pdfmeta.other.item', { key: entry.key, value: entry.value })}</li>
                {/each}
              </ul>
            </dd>
          </div>
        {/if}
      </dl>
      <ul class="plain notes">
        <li>
          {#if report.xmp === undefined}
            {t('pdfmeta.xmp.none')}
          {:else if report.xmp.unreadable}
            {t('pdfmeta.xmp.unreadable', { size: formatBytes(report.xmp.bytes, i18n.locale) })}
          {:else}
            {t('pdfmeta.xmp.summary', {
              count: report.xmp.properties.length,
              size: formatBytes(report.xmp.bytes, i18n.locale),
            })}
          {/if}
        </li>
        <li>
          {report.privateData > 0
            ? t('pdfmeta.private', { count: report.privateData })
            : t('pdfmeta.noPrivate')}
        </li>
        <li>{report.hasId ? t('pdfmeta.id') : t('pdfmeta.noId')}</li>
      </ul>
      {#if report.xmp !== undefined && report.xmp.properties.length > 0}
        <details class="xmp">
          <summary>{t('pdfmeta.xmp.list')}</summary>
          <dl class="facts">
            {#each report.xmp.properties as property, index (index)}
              <div>
                <dt>{property.name}</dt>
                <dd>{property.value}</dd>
              </div>
            {/each}
          </dl>
          {#if report.xmp.truncated}
            <p class="hint">{t('pdfmeta.xmp.truncated', { count: MAX_XMP_PROPERTIES })}</p>
          {/if}
        </details>
      {/if}
      {#if report.signed}
        <p class="problem">{t('pdfmeta.signed')}</p>
      {/if}
    </section>

    <RadioGroup
      inline
      label={t('pdfmeta.mode')}
      options={modeOptions}
      value={mode}
      onchange={onmode}
    />

    {#if mode === 'edit'}
      <div class="options">
        {#each FIELD_NAMES as name (name)}
          <Input
            keepHint
            label={label(name)}
            hint={hint(name)}
            bind:value={values[name]}
            maxlength={MAX_FIELD_CHARS}
            autocomplete="off"
            spellcheck={false}
          />
        {/each}
        <p class="hint">{t('pdfmeta.editHint')}</p>
        {#if !changed}
          <p class="hint">{t('pdfmeta.noChange')}</p>
        {/if}
      </div>
    {:else}
      <div class="options">
        <p class="hint">{t('pdfmeta.stripHint')}</p>
        {#if FIELD_NAMES.some((name) => report?.fields[name] !== '')}
          <p class="warning">{t('pdfmeta.strip.current')}</p>
          <dl class="facts">
            {#each FIELD_NAMES as name (name)}
              {#if report.fields[name] !== ''}
                <div>
                  <dt>{label(name)}</dt>
                  <dd>{report.fields[name]}</dd>
                </div>
              {/if}
            {/each}
          </dl>
        {/if}
      </div>
    {/if}

    <div class="actions">
      <Button data-action="start" disabled={!canStart} onclick={() => void start()}>
        {t(mode === 'edit' ? 'pdfmeta.start.edit' : 'pdfmeta.start.strip')}
      </Button>
      <Button data-action="cancel" variant="secondary" disabled={!working} onclick={cancel}>
        {t('pdf.action.cancel')}
      </Button>
    </div>
  {/if}

  <LiveStatus {status} {error} />

  {#if result !== undefined}
    <section class="results" aria-labelledby="pdfmeta-result">
      <h2 id="pdfmeta-result" class="sub">{t('pdfmeta.result')}</h2>
      <p class="file">
        <span class="file-name">{result.name}</span>
        <span class="meta">{formatBytes(result.size, i18n.locale)}</span>
        <Button
          href={result.url}
          download={result.name}
          aria-label={t('pdfmeta.downloadFile', { name: result.name })}
        >
          {t('pdf.action.download')}
        </Button>
      </p>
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

  .summary {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-3);
    max-width: 48rem;
  }

  .facts {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-2);
    margin: 0;
  }

  .facts div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-1) var(--k-space-3);
  }

  .facts dt {
    flex: 0 0 10rem;
    color: var(--k-fg-muted);
    overflow-wrap: anywhere;
  }

  .facts dd {
    flex: 1 1 14rem;
    margin: 0;
    overflow-wrap: anywhere;
  }

  .plain {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .notes {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-1);
  }

  .xmp summary {
    min-height: var(--k-tap-min);
    display: flex;
    align-items: center;
    cursor: pointer;
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    max-width: 40rem;
  }

  .problem {
    margin: 0;
    color: var(--k-danger);
  }

  .hint {
    margin: 0;
    color: var(--k-fg-muted);
  }

  .warning {
    margin: 0;
    font-weight: 500;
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

  .sub {
    margin: 0;
    font-size: 20px;
    font-weight: 500;
  }

  .file-name {
    flex: 1 1 12rem;
  }
</style>
