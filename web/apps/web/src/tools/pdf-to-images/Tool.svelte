<script lang="ts">
  import { Button, FileDrop, Input, Progress, Select } from '@mozra-the-great/kern';
  import ToolFrame from '../../app/ToolFrame.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/tools/pdf-to-images.ts';
  import { CANCEL, focusFirst, START } from '../../pdf/focus.ts';
  import { formatBytes } from '../../pdf/format.ts';
  import { failureText, isAbort, issueText } from '../../pdf/issues.ts';
  import LiveStatus from '../../pdf/LiveStatus.svelte';
  import { baseName } from '../../pdf/names.ts';
  import { SingleDocument } from '../../pdf/session.svelte.ts';
  import { buildZip, ZipLimitError } from '../../pdf/zip.ts';
  import { renderInWorker, type RenderRunner } from './client.ts';
  import { DEFAULT_QUALITY, FORMAT_INFO, type OutputFormat } from '../../images/formats.ts';
  import { renderFailureText } from './issues.ts';
  import { DEFAULT_DPI, DPIS } from './limits.ts';
  import { imageName, planPages, type PagesMode } from './plan.ts';
  import { createRenderPool } from './pool.ts';

  interface Picture {
    readonly name: string;
    readonly url: string;
    readonly size: number;
    readonly width: number;
    readonly height: number;
    readonly blob: Blob;
    readonly crc32: number;
  }

  const doc = new SingleDocument();

  let runner: RenderRunner | undefined;
  let controller: AbortController | undefined;
  let format = $state<OutputFormat>('png');
  let qualityText = $state(String(DEFAULT_QUALITY));
  let dpiText = $state(String(DEFAULT_DPI));
  let mode = $state<PagesMode>('all');
  let rangesText = $state('');
  let working = $state(false);
  let completed = $state(0);
  let total = $state(1);
  let pictures: Picture[] = $state([]);
  let zip: { url: string; name: string; size: number } | undefined = $state();
  let status = $state('');
  let error = $state('');

  const plan = $derived(planPages(mode, rangesText, doc.pageCount));
  const lossy = $derived(FORMAT_INFO[format].lossy);
  const quality = $derived(/^\d{1,3}$/.test(qualityText.trim()) ? Number(qualityText.trim()) : 0);
  const qualityValid = $derived(!lossy || (quality >= 1 && quality <= 100));
  const canConvert = $derived(plan.ok && qualityValid && !working);

  const formatOptions = $derived([
    { value: 'png', label: t('pdf2img.format.png') },
    { value: 'jpeg', label: t('pdf2img.format.jpeg') },
    { value: 'webp', label: t('pdf2img.format.webp') },
  ]);
  const dpiOptions = $derived(
    DPIS.map((dpi) => ({ value: String(dpi), label: t('pdf2img.dpi.option', { dpi }) })),
  );
  const modeOptions = $derived([
    { value: 'all', label: t('pdf2img.pages.all') },
    { value: 'range', label: t('pdf2img.pages.range') },
  ]);

  $effect(() => () => {
    controller?.abort();
    forgetResults();
    runner?.terminate();
    doc.dispose();
  });

  function pool(): RenderRunner {
    runner ??= createRenderPool();
    return runner;
  }

  function forgetResults(): void {
    for (const picture of pictures) {
      URL.revokeObjectURL(picture.url);
    }
    pictures = [];
    if (zip !== undefined) {
      URL.revokeObjectURL(zip.url);
      zip = undefined;
    }
  }

  async function onfiles(files: File[]): Promise<void> {
    // The drop zone of this tool takes one file; if it ever gave more, the first one is used.
    for (const file of files.slice(0, 1)) {
      forgetResults();
      error = '';
      status = t('pdf2img.reading', { name: file.name });
      const ok = await doc.open(file);
      if (ok) {
        status = t('pdf2img.opened', { name: file.name, count: doc.pageCount });
      } else if (doc.crashed) {
        status = '';
        error = failureText();
      } else if (doc.issue !== undefined) {
        status = '';
        error = issueText(doc.issue, file.name);
      }
    }
  }

  function onreject(files: File[]): void {
    error = t('pdf.drop.notPdf', { count: files.length });
  }

  async function convert(): Promise<void> {
    const source = doc.file;
    if (!plan.ok || source === undefined) {
      return;
    }
    const dpi = Number(dpiText);
    forgetResults();
    error = '';
    status = t('pdf2img.working');
    working = true;
    completed = 0;
    total = plan.pages.length;
    controller = new AbortController();
    const { signal } = controller;
    void focusFirst(CANCEL);
    try {
      const output = await renderInWorker(
        pool(),
        {
          file: source,
          pages: plan.pages,
          dpi,
          format,
          quality: lossy ? quality : DEFAULT_QUALITY,
        },
        {
          signal,
          onProgress: (done, steps) => {
            completed = done;
            total = steps;
          },
        },
      );
      if (!output.ok) {
        status = '';
        error = renderFailureText(output, { name: source.name, dpi, format });
        return;
      }
      pictures = output.images.map((image) => ({
        name: imageName(source.name, image.page, doc.pageCount, format),
        url: URL.createObjectURL(image.blob),
        size: image.blob.size,
        width: image.width,
        height: image.height,
        blob: image.blob,
        crc32: image.crc32,
      }));
      if (pictures.length > 1) {
        try {
          const archive = buildZip(
            pictures.map((picture) => ({
              name: picture.name,
              data: picture.blob,
              size: picture.size,
              crc32: picture.crc32,
            })),
          );
          zip = {
            url: URL.createObjectURL(archive),
            name: `${baseName(source.name)}_images.zip`,
            size: archive.size,
          };
        } catch (failure: unknown) {
          if (!(failure instanceof ZipLimitError)) {
            throw failure;
          }
        }
      }
      status = t('pdf2img.done', {
        count: pictures.length,
        size: formatBytes(
          pictures.reduce((sum, picture) => sum + picture.size, 0),
          i18n.locale,
        ),
      });
      if (pictures.length > 1 && zip === undefined) {
        status = `${status} ${t('pdf2img.noZip')}`;
      }
    } catch (failure: unknown) {
      if (isAbort(failure) || signal.aborted) {
        status = t('pdf2img.cancelled');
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

<ToolFrame id="pdf-to-images">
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

  {#if doc.state === 'ready' && doc.file !== undefined}
    <p class="file">
      <strong>{doc.file.name}</strong>
      <span class="meta">
        {t('pdf.file.meta', {
          count: doc.pageCount,
          size: formatBytes(doc.file.size, i18n.locale),
        })}
      </span>
    </p>

    <div class="options">
      <Select label={t('pdf2img.format')} options={formatOptions} bind:value={format} />
      {#if lossy}
        <Input
          keepHint
          label={t('pdf2img.quality')}
          hint={t('pdf2img.qualityHint')}
          error={qualityValid ? '' : t('pdf2img.qualityError')}
          bind:value={qualityText}
          inputmode="numeric"
          autocomplete="off"
        />
      {/if}
      <Select
        keepHint
        label={t('pdf2img.dpi')}
        hint={t('pdf2img.dpiHint')}
        options={dpiOptions}
        bind:value={dpiText}
      />
      <Select label={t('pdf2img.pages')} options={modeOptions} bind:value={mode} />
      {#if mode === 'range'}
        <Input
          keepHint
          label={t('pdf2img.rangesLabel')}
          hint={t('pdf2img.rangesHint')}
          error={rangesText.trim() === '' || plan.ok ? '' : plan.message}
          bind:value={rangesText}
          autocomplete="off"
          spellcheck={false}
        />
      {:else if !plan.ok}
        <p class="problem">{plan.message}</p>
      {/if}
    </div>

    {#if plan.ok}
      <p class="hint">{t('pdf2img.preview', { count: plan.pages.length })}</p>
    {/if}

    <div class="actions">
      <Button data-action="start" disabled={!canConvert} onclick={() => void convert()}>
        {t('pdf2img.start')}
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
      valueText={t('pdf.progress.steps', { completed, total })}
    />
  {/if}

  <LiveStatus {status} {error} />

  {#if pictures.length > 0}
    <section class="results" aria-labelledby="pdf2img-results">
      <h2 id="pdf2img-results" class="sub">{t('pdf2img.results')}</h2>
      {#if zip !== undefined}
        <div>
          <Button href={zip.url} download={zip.name}>
            {t('pdf2img.zip', { size: formatBytes(zip.size, i18n.locale) })}
          </Button>
        </div>
      {/if}
      <ul class="files" aria-labelledby="pdf2img-results">
        {#each pictures as picture (picture.url)}
          <li>
            <span class="file-name">{picture.name}</span>
            <span class="meta">
              {t('pdf2img.meta', {
                width: picture.width,
                height: picture.height,
                size: formatBytes(picture.size, i18n.locale),
              })}
            </span>
            <Button
              variant="secondary"
              size="sm"
              href={picture.url}
              download={picture.name}
              aria-label={t('pdf2img.downloadFile', { name: picture.name })}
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
