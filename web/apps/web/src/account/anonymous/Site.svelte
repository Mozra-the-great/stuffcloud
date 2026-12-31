<script lang="ts">
  import { Alert, Button, Progress, StatusMessage } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import CopyButton from '../../app/CopyButton.svelte';
  import { t, type AnonymousKey } from '../../i18n/pages/anonymous.ts';
  import { failureText } from '../failure.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import type { TextDraft } from '../texts/draft.svelte.ts';
  import TextFields from '../texts/TextFields.svelte';
  import { readDrop, type Selection } from '../upload/picked.ts';
  import PickFiles from '../upload/PickFiles.svelte';
  import { chosenOf, type Picked } from './chosen.ts';
  import type { AnonymousHosting } from './key.ts';
  import type { KeyedSite } from './keyed-site.svelte.ts';
  import Lifetime from './Lifetime.svelte';
  import { stateText } from './texts.ts';

  /** One site for whoever has its key (#54). For another one it has to be made anew (`{#key}`). */
  interface Props {
    keyed: KeyedSite;
    hosting: AnonymousHosting;
    /** The text to write. */
    draft: TextDraft;
    /** `text`: the draft was refused or did not arrive, and the visitor goes on with it. */
    begin: 'overview' | 'text';
    /** The visitor is done with the site; `deleted`: it is gone. */
    onleave: (why: 'closed' | 'deleted' | 'dead') => void;
  }

  let { keyed, hosting, draft, begin, onleave }: Props = $props();

  type Mode = 'overview' | 'files' | 'text' | 'end' | 'delete';
  // svelte-ignore state_referenced_locally
  let mode = $state<Mode>(begin);
  // svelte-ignore state_referenced_locally
  let lifetime = $state(hosting.defaultLifetime);
  /** What the text is based on; `undefined`: the site shows none yet. */
  let etag: string | undefined;
  let outdated = $state(false);
  /** The files are being read. */
  let reading = $state(false);
  let heading: HTMLElement | undefined = $state();
  const uid = $props.id();
  const headingId = `${uid}-heading`;

  const site = $derived(keyed.site);
  const busy = $derived(reading || keyed.doing !== undefined);
  /** It was published once, so it has an end that a new version keeps. */
  const hasEnd = $derived(site.ends !== undefined);
  const underWay = $derived(keyed.doing === 'sending' || keyed.doing === 'publishing');
  const step = $derived(underWay ? 'under-way' : mode);

  const TITLES: Readonly<Record<typeof step, AnonymousKey>> = {
    overview: 'anon.site',
    files: 'anon.newVersion',
    text: 'anon.write',
    end: 'anon.changeEnd',
    delete: 'anon.askDelete',
    'under-way': 'anon.underWay',
  };

  onMount(() => {
    // The site has just been made or opened: this is where the visitor goes on.
    heading?.focus();
    return (): void => {
      keyed.close();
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
    if (document.activeElement === document.body) {
      heading?.focus();
    }
    if (keyed.dead) {
      onleave('dead');
    }
  }

  function show(next: Mode): void {
    keyed.clear();
    void go(async () => {
      mode = next;
      await tick();
    });
  }

  async function upload(read: () => Promise<Picked>): Promise<void> {
    keyed.clear();
    reading = true;
    const chosen = await chosenOf(await read(), hosting.most);
    reading = false;
    if (chosen.kind === 'mistake') {
      keyed.notice = chosen.text;
      return;
    }
    mode = 'overview';
    await keyed.send(chosen.files, hasEnd ? undefined : lifetime);
  }

  async function openText(): Promise<void> {
    outdated = false;
    if (site.text) {
      const text = await keyed.readText();
      if (text === undefined) {
        return;
      }
      ({ etag } = text);
      draft.load(text);
    }
    mode = 'text';
  }

  async function saveText(): Promise<string | undefined> {
    outdated = false;
    const answer = await keyed.saveText(draft.plain, etag, hasEnd ? undefined : lifetime);
    if (answer.kind === 'saved') {
      mode = 'overview';
      await tick();
      heading?.focus();
      return undefined;
    }
    if (answer.kind === 'not-saved') {
      ({ outdated } = answer);
      if (keyed.dead) {
        onleave('dead');
      }
      return undefined;
    }
    const { field, text } = draft.refuse(answer.fields);
    if (field === undefined) {
      keyed.notice = (): string =>
        text === undefined ? failureText({ kind: 'refused' }) : t(text);
    }
    return field;
  }
</script>

<!-- The browser asks before it closes the tab: there is no other way to the key. -->
<svelte:window
  onbeforeunload={(event: BeforeUnloadEvent) => {
    if (keyed.showsKey || underWay) {
      event.preventDefault();
    }
  }}
/>

<div class="site">
  <h2 id={headingId} tabindex="-1" bind:this={heading}>
    {t(TITLES[step], { address: site.address })}
  </h2>
  {#if keyed.showsKey}
    <Alert tone="warn" title={t('anon.keyTitle')}>
      <p>{t('anon.keyWhat')}</p>
      <code>{keyed.client.key}</code>
      {#snippet actions()}
        <CopyButton text={keyed.client.key} label={t('anon.copyKey')} value={t('anon.key')} />
        <Button
          size="sm"
          onclick={() =>
            void go(async () => {
              keyed.showsKey = false;
              await tick();
            })}
        >
          {t('anon.kept')}
        </Button>
      {/snippet}
    </Alert>
  {/if}
  {#if step === 'under-way'}
    <Progress value={keyed.share} max={1} label={t('anon.sending')} hideLabel showValue />
    {#if keyed.doing === 'sending'}
      <div>
        <Button
          variant="secondary"
          onclick={() => {
            keyed.cancel();
          }}
        >
          {t('anon.cancel')}
        </Button>
      </div>
    {/if}
  {:else if step === 'overview'}
    <p>{stateText(site)}</p>
    {#if site.state === 'published' && !site.blocked}
      <p>
        <a
          href="{window.location.protocol}//{site.address}/"
          target="_blank"
          rel="noopener noreferrer"
        >
          {site.address}
        </a>
      </p>
    {/if}
    <div class="actions">
      {#if keyed.waits}
        <Button disabled={busy} onclick={() => void go(() => keyed.goOn())}>
          {t('anon.goOn')}
        </Button>
      {/if}
      {#if !site.text}
        <Button
          variant={hasEnd || keyed.waits ? 'secondary' : 'primary'}
          disabled={busy}
          onclick={() => {
            show('files');
          }}
        >
          {t(hasEnd ? 'anon.replaceFiles' : 'anon.chooseFiles')}
        </Button>
      {/if}
      {#if site.text || !hasEnd}
        <Button variant="secondary" disabled={busy} onclick={() => void go(openText)}>
          {t(site.text ? 'anon.editText' : 'anon.writeText')}
        </Button>
      {/if}
      {#if hasEnd}
        <Button
          variant="secondary"
          disabled={busy}
          onclick={() => {
            show('end');
          }}
        >
          {t('anon.setEnd')}
        </Button>
        {#if site.state === 'published'}
          <Button
            variant="secondary"
            disabled={busy}
            onclick={() => void go(() => keyed.takeDown())}
          >
            {t('anon.takeDown')}
          </Button>
        {:else if site.state === 'unpublished'}
          <Button variant="secondary" disabled={busy} onclick={() => void go(() => keyed.putUp())}>
            {t('anon.putOnline')}
          </Button>
        {/if}
      {/if}
      <Button
        variant="secondary"
        disabled={busy}
        onclick={() => {
          show('delete');
        }}
      >
        {t('anon.delete')}
      </Button>
      {#if !keyed.showsKey}
        <Button
          variant="secondary"
          disabled={busy}
          onclick={() => {
            onleave('closed');
          }}
        >
          {t('anon.close')}
        </Button>
      {/if}
    </div>
  {:else if step === 'files'}
    <p>{t('anon.needs')}</p>
    {#if !hasEnd}
      <Lifetime {hosting} disabled={busy} bind:value={lifetime} />
    {/if}
    <PickFiles
      disabled={busy}
      onselect={(selection: Selection) => void go(() => upload(() => Promise.resolve(selection)))}
      ondropped={(entries: readonly FileSystemEntry[]) =>
        void go(() => upload(() => readDrop(entries)))}
    >
      {@render back()}
    </PickFiles>
  {:else if step === 'text'}
    {#if !hasEnd}
      <Lifetime {hosting} disabled={busy} bind:value={lifetime} />
    {/if}
    <div class="wide">
      <AccountForm
        labelledby={headingId}
        submit={t('anon.publish')}
        working={t('anon.working')}
        check={() => draft.check()}
        send={saveText}
      >
        <TextFields
          {draft}
          onedit={() => {
            keyed.result = undefined;
          }}
        />
      </AccountForm>
    </div>
    <div class="actions">
      {#if outdated}
        <Button variant="secondary" disabled={busy} onclick={() => void go(openText)}>
          {t('edit.reload')}
        </Button>
      {/if}
      {@render back()}
    </div>
  {:else if step === 'end'}
    <p>{stateText(site)}</p>
    <Lifetime {hosting} disabled={busy} bind:value={lifetime} />
    <div class="actions">
      <Button
        loading={busy}
        loadingLabel={t('anon.working')}
        onclick={() =>
          void go(async () => {
            if (await keyed.setEnd(lifetime)) {
              mode = 'overview';
            }
          })}
      >
        {t('anon.setEnd')}
      </Button>
      {@render back()}
    </div>
  {:else}
    <p>{t('anon.deleteWhat')}</p>
    <div class="actions">
      <Button
        variant="danger"
        loading={busy}
        loadingLabel={t('anon.working')}
        onclick={() =>
          void go(async () => {
            if (await keyed.remove()) {
              onleave('deleted');
            }
          })}
      >
        {t('anon.delete')}
      </Button>
      {@render back()}
    </div>
  {/if}
  <StatusMessage
    kind="status"
    message={reading
      ? t('anon.reading')
      : keyed.doing === 'publishing'
        ? t('anon.publishing')
        : keyed.doing === 'sending'
          ? t('anon.sending')
          : (keyed.result?.() ?? '')}
  />
  <StatusMessage kind="alert" message={keyed.notice?.() ?? ''} />
</div>

{#snippet back()}
  <Button
    variant="secondary"
    disabled={busy}
    onclick={() => {
      show('overview');
    }}
  >
    {t('anon.back')}
  </Button>
{/snippet}

<style>
  .site {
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

  code {
    display: block;
    margin-top: var(--k-space-3);
    padding: var(--k-space-3);
    font-family: var(--k-font-mono);
    background: var(--k-bg-sunken);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }

  .wide,
  .wide > :global(form) {
    width: 100%;
    max-width: var(--k-width-content);
  }
</style>
