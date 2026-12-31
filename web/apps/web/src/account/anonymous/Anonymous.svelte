<script lang="ts">
  import { Input, SegmentedControl, Select, StatusMessage } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import ErrorState from '../../app/ErrorState.svelte';
  import { t } from '../../i18n/pages/anonymous.ts';
  import { amountText } from '../amount.ts';
  import type { Text } from '../desk/desk.svelte.ts';
  import { failureText } from '../failure.ts';
  import { keepingFocus } from '../focus.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import { LOGIN_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import { TextDraft } from '../texts/draft.svelte.ts';
  import TextFields from '../texts/TextFields.svelte';
  import { readDrop, type Selection } from '../upload/picked.ts';
  import PickFiles from '../upload/PickFiles.svelte';
  import { chosenOf, type Picked } from './chosen.ts';
  import {
    createSite,
    KeyClient,
    readAnonymousHosting,
    type AnonymousHosting,
    type Lifetime,
  } from './key.ts';
  import { KeyedSite } from './keyed-site.svelte.ts';
  import LifetimeSelect from './Lifetime.svelte';
  import Site from './Site.svelte';
  import { refusalText } from './texts.ts';

  /**
   * Files or a text for a while, without an account (#54, ADR 0083). The key of a site is in the memory of this page and in the field
   * that it is typed into, and nowhere else: not in the address, not in a storage of the browser, not in a message.
   */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  /** 32 random bytes in lowercase hex, the form the server writes. */
  const KEY = /^[0-9a-f]{64}$/;
  const newDraft = (): TextDraft =>
    new TextDraft({ title: '', files: [{ name: 'text.md', language: '', content: '' }] });

  const uid = $props.id();
  const newId = `${uid}-new`;
  const keyId = `${uid}-key`;
  let hosting = $state.raw<AnonymousHosting | undefined>();
  let silent = $state(false);
  let opened = $state.raw<
    { readonly keyed: KeyedSite; readonly begin: 'overview' | 'text' } | undefined
  >();
  let kind = $state('files');
  let zone = $state('');
  let lifetime = $state<Lifetime>('1d');
  let draft = $state.raw(newDraft());
  let typed = $state('');
  let keyError = $state.raw<Text | undefined>();
  /** The files are being read, or the site is being made. */
  let busy = $state(false);
  let notice = $state.raw<Text | undefined>();
  let result = $state.raw<Text | undefined>();
  let title: HTMLElement | undefined = $state();
  let here = true;

  async function look(): Promise<void> {
    silent = false;
    const found = await readAnonymousHosting(session);
    silent = found === undefined;
    if (found !== undefined) {
      hosting = found;
      zone = found.zones[0] ?? '';
      lifetime = found.defaultLifetime;
    }
  }

  onMount(() => {
    void look();
    return (): void => {
      here = false;
    };
  });

  function clear(): void {
    notice = undefined;
    result = undefined;
  }

  /** Makes a site; `undefined`: the page says why there is none, or the visitor has left. */
  async function make(maxDays: number): Promise<KeyedSite | undefined> {
    const made = await createSite(session, zone);
    if (made.kind !== 'made') {
      notice = refusalText(made, maxDays);
      return undefined;
    }
    const { client, site } = made;
    if (!here) {
      // Nobody will ever see its key.
      await client.remove();
      return undefined;
    }
    return new KeyedSite({ client, site, maxDays, fresh: true });
  }

  async function upload(
    read: () => Promise<Picked>,
    { most, maxDays }: AnonymousHosting,
  ): Promise<void> {
    clear();
    busy = true;
    await keepingFocus(async () => {
      const chosen = await chosenOf(await read(), most);
      if (chosen.kind === 'mistake') {
        notice = chosen.text;
      } else {
        const keyed = await make(maxDays);
        if (keyed !== undefined) {
          void keyed.send(chosen.files, lifetime);
          opened = { keyed, begin: 'overview' };
        }
      }
      busy = false;
      await tick();
    });
  }

  async function write({ maxDays }: AnonymousHosting): Promise<undefined> {
    clear();
    const keyed = await make(maxDays);
    if (keyed === undefined) {
      return;
    }
    const answer = await keyed.saveText(draft.plain, undefined, lifetime);
    if (answer.kind === 'fields') {
      const { field, text } = draft.refuse(answer.fields);
      if (field === undefined) {
        keyed.notice = (): string =>
          text === undefined ? failureText({ kind: 'refused' }) : t(text);
      }
    }
    opened = { keyed, begin: answer.kind === 'saved' ? 'overview' : 'text' };
  }

  function checkKey(): string | undefined {
    keyError = KEY.test(typed.trim()) ? undefined : (): string => t('anon.keyForm');
    return keyError === undefined ? undefined : 'key';
  }

  async function open({ maxDays }: AnonymousHosting): Promise<string | undefined> {
    clear();
    const client = new KeyClient(session, typed.trim());
    const answer = await client.read();
    if (answer.kind === 'done') {
      typed = '';
      opened = {
        keyed: new KeyedSite({ client, site: answer.site, maxDays, fresh: false }),
        begin: 'overview',
      };
      return undefined;
    }
    if (answer.kind === 'dead') {
      keyError = (): string => t('anon.dead');
      return 'key';
    }
    notice = refusalText(answer, maxDays);
    return undefined;
  }

  async function leave(why: 'closed' | 'deleted' | 'dead'): Promise<void> {
    opened = undefined;
    draft = newDraft();
    clear();
    if (why === 'deleted') {
      result = (): string => t('anon.deleted');
    } else if (why === 'dead') {
      notice = (): string => t('anon.dead');
    }
    await tick();
    title?.focus();
  }
</script>

{#if silent}
  <ErrorState offline={!navigator.onLine} onretry={() => void look()} />
{:else}
  <section class="page" aria-busy={hosting === undefined}>
    <h1 class="page-title" tabindex="-1" bind:this={title}>{t('anon.title')}</h1>
    {#if hosting === undefined}
      <p>{t('anon.loading')}</p>
    {:else if opened !== undefined}
      {#key opened.keyed}
        <Site
          keyed={opened.keyed}
          begin={opened.begin}
          {hosting}
          {draft}
          onleave={(why: 'closed' | 'deleted' | 'dead') => void leave(why)}
        />
      {/key}
    {:else}
      {@const offer = hosting}
      {#if offer.available}
        <p>{t('anon.about')}</p>
        <ul>
          <li>{t('anon.internal')}</li>
          <li>{t('anon.ends', { count: offer.maxDays })}</li>
          <li>
            {t('anon.size', { size: amountText(offer.most.bytes), count: offer.most.files })}
          </li>
          <li>{t('anon.noScripts')}</li>
        </ul>
      {:else}
        <p>{t('anon.unavailable')}</p>
        <ul>
          <li>{t('anon.whyOff')}</li>
          <li>{t('anon.whyOutside')}</li>
        </ul>
      {/if}
      <p>{t('anon.more')} <a href={LOGIN_PATH}>{t('anon.login')}</a></p>
      {#if offer.available}
        <div class="part">
          <h2 id={newId}>{t('anon.new')}</h2>
          <SegmentedControl
            label={t('anon.kind')}
            options={[
              { value: 'files', label: t('anon.kindFiles') },
              { value: 'text', label: t('anon.kindText') },
            ]}
            disabled={busy}
            bind:value={kind}
          />
          {#if offer.zones.length > 1}
            <Select
              label={t('anon.zone')}
              options={offer.zones.map((one) => ({ value: one, label: one }))}
              disabled={busy}
              bind:value={zone}
            />
          {/if}
          <LifetimeSelect hosting={offer} disabled={busy} bind:value={lifetime} />
          {#if kind === 'files'}
            <p>{t('anon.needs')}</p>
            <PickFiles
              disabled={busy}
              onselect={(selection: Selection) =>
                void upload(() => Promise.resolve(selection), offer)}
              ondropped={(entries: readonly FileSystemEntry[]) =>
                void upload(() => readDrop(entries), offer)}
            />
          {:else}
            <div class="wide">
              <AccountForm
                labelledby={newId}
                submit={t('anon.publish')}
                working={t('anon.working')}
                check={() => draft.check()}
                send={() => write(offer)}
              >
                <TextFields {draft} onedit={clear} />
              </AccountForm>
            </div>
          {/if}
        </div>
      {/if}
      <!-- Before the other form, so that what is said about an upload is next to it. -->
      <StatusMessage kind="status" message={busy ? t('anon.reading') : (result?.() ?? '')} />
      <StatusMessage kind="alert" message={notice?.() ?? ''} />
      <div class="part">
        <h2 id={keyId}>{t('anon.manage')}</h2>
        <p>{t('anon.manageWhat')}</p>
        <AccountForm
          labelledby={keyId}
          submit={t('anon.open')}
          working={t('anon.working')}
          check={checkKey}
          send={() => open(offer)}
        >
          <Input
            label={t('anon.key')}
            hint={t('anon.keyHint')}
            name="key"
            autocomplete="off"
            autocapitalize="none"
            spellcheck={false}
            error={keyError?.() ?? ''}
            oninput={() => {
              keyError = undefined;
            }}
            bind:value={typed}
          />
        </AccountForm>
      </div>
    {/if}
  </section>
{/if}

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
  }

  .part + .part {
    padding-top: var(--k-space-6);
    border-top: var(--k-border-w) solid var(--k-border);
  }

  h2,
  p,
  ul {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  p,
  ul {
    max-width: var(--k-prose-measure);
  }

  .wide,
  .wide > :global(form) {
    width: 100%;
    max-width: var(--k-width-content);
  }
</style>
