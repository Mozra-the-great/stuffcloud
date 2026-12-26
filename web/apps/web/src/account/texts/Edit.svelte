<script lang="ts">
  import { Button, Input, StatusMessage, Textarea } from '@mozra-the-great/kern';
  import { onMount, tick } from 'svelte';
  import '../../app/pages/page.css';
  import ErrorState from '../../app/ErrorState.svelte';
  import { t, type TextsKey } from '../../i18n/pages/texts.ts';
  import { failureText } from '../failure.ts';
  import { takeSecret } from '../fragment.ts';
  import AccountForm from '../pages/AccountForm.svelte';
  import { sharedSession, type SessionStore } from '../session.ts';
  import {
    fieldTexts,
    firstField,
    notSavedText,
    readText,
    saveText,
    type DraftFile,
  } from './linked.ts';

  /** A text for whoever has its edit link, without an account (#51, ADR 0069). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  /** `none`: the address has no link; `dead`: the link opens nothing. */
  type Status = 'none' | 'broken' | 'loading' | 'dead' | 'refused' | 'silent' | 'edit';
  interface FormFile {
    /** Stays while files come and go. */
    readonly key: number;
    name: string;
    language: string;
    content: string;
  }

  const uid = $props.id();
  const headingId = `${uid}-heading`;
  let status = $state<Status>('none');
  // In memory only: `takeSecret` has removed it from the address.
  let secret: string | undefined;
  let address = $state('');
  let etag = '';
  let title = $state('');
  let files = $state<FormFile[]>([]);
  let errors = $state.raw<Readonly<Record<string, TextsKey | undefined>>>({});
  let notice = $state.raw<(() => string) | undefined>();
  let result = $state.raw<(() => string) | undefined>();
  /** Somebody else has changed the text: it can be loaded again. */
  let outdated = $state(false);
  let adder: HTMLElement | undefined = $state();
  let keys = 0;
  /** The number of the link that is open: an answer about another one comes too late. */
  let turn = 0;

  function formFile({ name, language, content }: DraftFile): FormFile {
    keys += 1;
    return { key: keys, name, language, content };
  }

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
    ({ address, etag, title } = answer.text);
    files = answer.text.files.map(formFile);
    errors = {};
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

  function errorOf(field: string): string {
    const key = errors[field];
    return key === undefined ? '' : t(key);
  }

  function edited(field: string): void {
    result = undefined;
    errors = { ...errors, [field]: undefined };
  }

  function check(): string | undefined {
    const missing = files.flatMap(({ name }, index) =>
      name.trim() === '' ? [[`files/${String(index)}/name`, 'edit.nameMissing'] as const] : [],
    );
    errors = Object.fromEntries(missing);
    return missing[0]?.[0];
  }

  async function send(): Promise<string | undefined> {
    if (secret === undefined) {
      return undefined;
    }
    notice = undefined;
    result = undefined;
    outdated = false;
    const mine = turn;
    const draft = $state.snapshot({ title, files });
    const answer = await saveText(session, secret, etag, draft);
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
    errors = fieldTexts(answer.fields);
    const first = firstField(errors, draft);
    if (first === undefined) {
      const all = errors['files'];
      notice = (): string => (all === undefined ? failureText({ kind: 'refused' }) : t(all));
    }
    return first;
  }

  async function add(): Promise<void> {
    result = undefined;
    files.push(formFile({ name: '', language: '', content: '' }));
    await tick();
    document.querySelector<HTMLElement>(`[name="files/${String(files.length - 1)}/name"]`)?.focus();
  }

  async function remove(index: number): Promise<void> {
    result = undefined;
    // They are named by their place, which changes.
    errors = {};
    files.splice(index, 1);
    await tick();
    adder?.querySelector('button')?.focus();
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
          {check}
          {send}
        >
          <Input
            label={t('edit.name')}
            hint={t('edit.nameHint')}
            name="title"
            autocomplete="off"
            error={errorOf('title')}
            oninput={() => {
              edited('title');
            }}
            bind:value={title}
          />
          {#each files as file, index (file.key)}
            {@const field = `files/${String(index)}`}
            <fieldset>
              <legend>{t('edit.file', { number: index + 1 })}</legend>
              <Input
                label={t('edit.fileName')}
                hint={t('edit.fileNameHint')}
                name={`${field}/name`}
                autocomplete="off"
                autocapitalize="none"
                spellcheck={false}
                error={errorOf(`${field}/name`)}
                oninput={() => {
                  edited(`${field}/name`);
                }}
                bind:value={file.name}
              />
              <Input
                label={t('edit.language')}
                hint={t('edit.languageHint')}
                name={`${field}/language`}
                autocomplete="off"
                autocapitalize="none"
                spellcheck={false}
                error={errorOf(`${field}/language`)}
                oninput={() => {
                  edited(`${field}/language`);
                }}
                bind:value={file.language}
              />
              <Textarea
                label={t('edit.content')}
                name={`${field}/content`}
                rows={12}
                autocomplete="off"
                autocapitalize="off"
                spellcheck={false}
                error={errorOf(`${field}/content`)}
                oninput={() => {
                  edited(`${field}/content`);
                }}
                bind:value={file.content}
              />
              {#if files.length > 1}
                <div>
                  <Button variant="secondary" size="sm" onclick={() => void remove(index)}>
                    {t('edit.remove', { number: index + 1 })}
                  </Button>
                </div>
              {/if}
            </fieldset>
          {/each}
          <div bind:this={adder}>
            <Button variant="secondary" onclick={() => void add()}>{t('edit.add')}</Button>
          </div>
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

  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    min-width: 0;
    margin: 0;
    padding: var(--k-space-4);
    border: var(--k-border-w) solid var(--k-border);
    border-radius: var(--k-radius-field);
  }

  legend {
    padding: 0 var(--k-space-2);
    font-weight: 500;
  }
</style>
