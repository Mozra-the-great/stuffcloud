<script lang="ts">
  import { Button, FileDrop, Progress, StatusMessage } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import { t, type UploadKey } from '../../i18n/pages/upload.ts';
  import { amountText } from '../amount.ts';
  import type { SessionStore } from '../session.ts';
  import type { Files } from '../usage/usage.ts';
  import { entriesOf, readDrop, selectionOf } from './picked.ts';
  import { createBundleRunner } from './runner.ts';
  import { SiteUpload, type Phase } from './site-upload.svelte.ts';
  import type { Target } from './site.ts';
  import { MOST_NAMES, namesText } from './texts.ts';

  /**
   * A folder, files or an archive as the new version of one site, and its publication (#52). It knows nothing of the page it is
   * on, so the way to a new site (#58) can take it in. For another site it has to be made anew (`{#key}`).
   *
   * `FileDrop` knows no folders, so their part of it is here, waiting for kern#273.
   */
  interface Props {
    session: SessionStore;
    target: Target;
    /** What one version of a site may have. */
    most: Files;
    /** How many times its own size may come out of an archive. */
    ratio: number;
    /** Something is on its way: the site must not be changed. */
    busy?: boolean;
    onsignedout: () => void;
  }

  let { session, target, most, ratio, busy = $bindable(false), onsignedout }: Props = $props();

  const runner = createBundleRunner();
  // svelte-ignore state_referenced_locally
  const upload = new SiteUpload({ session, target, most, ratio, runner, onsignedout });
  let heading: HTMLElement | undefined = $state();
  let folder: HTMLInputElement | undefined = $state();
  /** A drop is being handled whose files come from its entries, which know the folders. Without entries `FileDrop` has the files. */
  let dropping = false;
  let walking = $state(false);

  /** The steps of the page: each has its heading, which takes the focus when the step begins. */
  type Step = 'reading' | 'silent' | 'choosing' | 'under-way' | 'waiting' | 'published';
  const stepOf = ({ kind }: Phase): Step =>
    kind === 'packing' || kind === 'sending' || kind === 'checking' ? 'under-way' : kind;
  const step = $derived(stepOf(upload.phase));

  const TITLES: Readonly<Record<Step, UploadKey>> = {
    reading: 'upload.choose',
    silent: 'upload.silent',
    choosing: 'upload.choose',
    'under-way': 'upload.underWay',
    waiting: 'upload.waiting',
    published: 'upload.published',
  };
  const DOING: Readonly<Partial<Record<Phase['kind'], UploadKey>>> = {
    reading: 'upload.reading',
    packing: 'upload.packing',
    sending: 'upload.sending',
    checking: 'upload.checking',
  };
  const doing = $derived(walking ? 'upload.walking' : DOING[upload.phase.kind]);

  $effect(() => {
    busy = walking || upload.working || upload.underWay;
  });

  onMount(() => {
    void upload.look();
    return (): void => {
      upload.close();
      runner.terminate();
    };
  });

  /** Does it, and brings the focus to the step that it led to. */
  async function go(work: () => Promise<unknown>): Promise<void> {
    const before = step;
    const done = work();
    await tick();
    if (step !== before) {
      heading?.focus();
    }
    await done;
    await tick();
    // The button that was pressed can be gone with its step.
    if (document.activeElement === document.body || document.activeElement === heading) {
      heading?.focus();
    }
  }

  async function drop(entries: readonly FileSystemEntry[]): Promise<void> {
    walking = true;
    const selection = await readDrop(entries);
    walking = false;
    await upload.start(selection);
  }
</script>

<div class="upload">
  <h2 tabindex="-1" bind:this={heading}>{t(TITLES[step], { site: target.address })}</h2>
  {#if step === 'choosing'}
    <p>{t('upload.needs', { size: amountText(most.bytes), files: most.files })}</p>
    <div
      class="pick"
      role="presentation"
      ondropcapture={(event: DragEvent) => {
        const entries = entriesOf(event.dataTransfer?.items ?? []);
        dropping = entries.length > 0;
        if (dropping && !busy) {
          void go(() => drop(entries));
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
        disabled={busy}
        onfiles={(files) => {
          if (!dropping) {
            void go(() => upload.start(selectionOf(files)));
          }
        }}
      />
    </div>
    <div class="actions">
      <Button variant="secondary" disabled={busy} onclick={() => folder?.click()}>
        {t('upload.pickFolder')}
      </Button>
      {#if upload.archive !== undefined}
        <Button disabled={busy} onclick={() => void go(() => upload.again())}>
          {t('upload.again')}
        </Button>
      {/if}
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
            void go(() => upload.start(selectionOf(files)));
          }
        }}
      />
    </div>
  {:else if step === 'under-way'}
    <Progress
      value={upload.share}
      max={1}
      label={t(doing ?? 'upload.sending')}
      hideLabel
      showValue
    />
    <div>
      <Button
        variant="secondary"
        onclick={() => {
          upload.cancel();
        }}
      >
        {t('upload.cancel')}
      </Button>
    </div>
  {:else if step === 'silent'}
    <div>
      <Button variant="secondary" onclick={() => void go(() => upload.look())}>
        {t('upload.look')}
      </Button>
    </div>
  {:else if upload.phase.kind === 'waiting'}
    {@const { version, leftOut } = upload.phase}
    <p>
      {t('upload.content', { size: amountText(version.files.bytes), count: version.files.files })}
    </p>
    {#if leftOut !== undefined && leftOut.count > 0}
      <p>
        {t(leftOut.count > MOST_NAMES ? 'upload.leftOutMore' : 'upload.leftOut', {
          count: leftOut.count,
          names: namesText(leftOut.names),
        })}
      </p>
    {/if}
    {#if version.state !== 'draft'}
      <p>{t('upload.receiving')}</p>
    {/if}
    <div class="actions">
      {#if version.state === 'draft'}
        <Button
          loading={upload.working}
          loadingLabel={t('upload.working')}
          onclick={() => void go(() => upload.publish())}
        >
          {t('upload.publish')}
        </Button>
      {:else}
        <Button disabled={upload.working} onclick={() => void go(() => upload.look())}>
          {t('upload.look')}
        </Button>
      {/if}
      <Button
        variant="secondary"
        disabled={upload.working}
        onclick={() => void go(() => upload.discard())}
      >
        {t('upload.discard')}
      </Button>
    </div>
  {:else if step === 'published'}
    {#if upload.notice === undefined}
      <p>{t('upload.publishedText')}</p>
    {/if}
    <p>
      <a
        href="{window.location.protocol}//{target.address}/"
        target="_blank"
        rel="noopener noreferrer"
      >
        {t('upload.open')}
      </a>
    </p>
    <div>
      <Button variant="secondary" onclick={() => void go(() => upload.look())}>
        {t('upload.more')}
      </Button>
    </div>
  {/if}
  <StatusMessage
    kind="status"
    message={doing === undefined ? (upload.result?.() ?? '') : t(doing)}
  />
  <StatusMessage kind="alert" message={upload.notice?.() ?? ''} />
</div>

<style>
  .upload {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
    overflow-wrap: anywhere;
  }

  h2,
  p {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p {
    max-width: var(--k-prose-measure);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
