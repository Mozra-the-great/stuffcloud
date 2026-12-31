<script lang="ts">
  import { Button, StatusMessage } from '@mozra-the-great/kern';
  import { onMount } from 'svelte';
  import '../../app/pages/page.css';
  import ErrorState from '../../app/ErrorState.svelte';
  import { t } from '../../i18n/pages/texts.ts';
  import { failureText } from '../failure.ts';
  import { takeSecret } from '../fragment.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import { sharedSession, type SessionStore } from '../session.ts';
  import { TextDraft } from './draft.svelte.ts';
  import { notSavedText, readText, saveText } from './linked.ts';
  import TextFields from './TextFields.svelte';

  /** A text for whoever has its edit link, without an account (#51, ADR 0069). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  /** `none`: the address has no link; `dead`: the link opens nothing. */
  type Status = 'none' | 'broken' | 'loading' | 'dead' | 'refused' | 'silent' | 'edit';

  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let status = $state<Status>('none');
  // In memory only: `takeSecret` has removed it from the address.
  let secret: string | undefined;
  let address = $state('');
  let etag = '';
  const draft = new TextDraft({ title: '', files: [] });
  let notice = $state.raw<(() => string) | undefined>();
  let result = $state.raw<(() => string) | undefined>();
  /** Somebody else has changed the text: it can be loaded again. */
  let outdated = $state(false);
  /** The number of the link that is open: an answer about another one comes too late. */
  let turn = 0;

  async function load(): Promise<void> {
    turn += 1;
    const mine = turn;
    if (secret === undefined) {
      return;
    }
    status = 'loading';
    const answer = await readText(session, secret);
    if (mine !== turn) {
      return;
    }
    if (answer.kind !== 'read') {
      const { kind } = answer;
      status = kind === 'dead' ? 'dead' : kind === 'unreachable' ? 'silent' : 'refused';
      notice = kind === 'wait' ? (): string => failureText(answer) : undefined;
      return;
    }
    ({ address, etag } = answer.text);
    draft.load(answer.text);
    notice = undefined;
    outdated = false;
    status = 'edit';
  }

  function readLink(): void {
    const link = takeSecret('text');
    if (link.kind === 'none') {
      return;
    }
    turn += 1;
    result = undefined;
    notice = undefined;
    secret = link.kind === 'secret' ? link.value : undefined;
    status = link.kind === 'secret' ? 'loading' : 'broken';
    void load();
  }
  // Before anything else of the page runs, so that the address has it for as short as possible.
  readLink();

  onMount(() => (): void => {
    turn += 1;
  });

  async function send(): Promise<string | undefined> {
    if (secret === undefined) {
      return undefined;
    }
    notice = undefined;
    result = undefined;
    outdated = false;
    const mine = turn;
    const answer = await saveText(session, secret, etag, draft.plain);
    if (mine !== turn) {
      return undefined;
    }
    if (answer.kind === 'saved') {
      etag = answer.etag;
      result = (): string => t('edit.saved', { address });
      return undefined;
    }
    if (answer.kind !== 'fields') {
      outdated = answer.kind === 'changed';
      notice = (): string => notSavedText(answer);
      return undefined;
    }
    const { field, text } = draft.refuse(answer.fields);
    if (field === undefined) {
      notice = (): string => (text === undefined ? failureText({ kind: 'refused' }) : t(text));
    }
    return field;
  }
</script>

<!-- Another edit link opened in this tab changes the fragment only: the page is not loaded again. -->
<svelte:window onhashchange={readLink} />

{#if status === 'silent'}
  <ErrorState offline={!navigator.onLine} onretry={() => void load()} />
{:else}
  <section class="page" aria-busy={status === 'loading'}>
    <h1 class="page-title" id={headingId}>{t('edit.title')}</h1>
    {#if status === 'edit'}
      <p>{t('edit.about', { address })}</p>
      <div class="wide">
        <AccountForm
          labelledby={headingId}
          submit={t('edit.save')}
          working={t('edit.saving')}
          check={() => draft.check()}
          {send}
        >
          <TextFields
            {draft}
            onedit={() => {
              result = undefined;
            }}
          />
        </AccountForm>
      </div>
    {:else if status === 'loading'}
      <p>{t('edit.loading')}</p>
    {:else if status === 'none'}
      <p>{t('edit.none')}</p>
    {:else if status === 'refused'}
      <p role="alert">{notice?.() ?? failureText({ kind: 'refused' })}</p>
    {:else}
      <p role="alert">{t(status === 'broken' ? 'edit.broken' : 'edit.dead')}</p>
    {/if}
    {#if status === 'edit'}
      <StatusMessage kind="status" tone="ok" message={result?.() ?? ''} />
      <StatusMessage kind="alert" message={notice?.() ?? ''} />
      {#if outdated}
        <div>
          <Button variant="secondary" onclick={() => void load()}>{t('edit.reload')}</Button>
        </div>
      {/if}
    {/if}
  </section>
{/if}

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
    overflow-wrap: anywhere;
  }

  .wide,
  .wide > :global(form) {
    width: 100%;
    max-width: var(--k-width-content);
  }
</style>
