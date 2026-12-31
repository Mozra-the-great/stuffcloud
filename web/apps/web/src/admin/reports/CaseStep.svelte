<script lang="ts">
  import { Button, Checkbox, Textarea } from '@mozra-the-great/kern';
  import { tick, untrack } from 'svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import type { FieldErrors } from '../groups.ts';
  import {
    handleCase,
    MAX_MESSAGE,
    MAX_NOTE,
    readCase,
    type Case,
    type WholeCase,
  } from '../reports.ts';
  import BanStep from './BanStep.svelte';
  import { firstOf, refusedTexts, tooLong } from './fields.ts';
  import Said from './Said.svelte';
  import {
    outcomeText,
    REASON_TEXTS,
    reasonsText,
    STATE_TEXTS,
    whenText,
    whoText,
  } from './texts.ts';

  /**
   * What was reported about one site, and what a moderator can do about it (#55, ADR 0082 and 0084). The notes come from
   * strangers: they are shown as text and nothing in them is a link, and neither is the address of the site.
   */
  interface Props {
    session: SessionStore;
    /** Whose password a step-up asks for. */
    login: string;
    desk: Desk<Case>;
    first: WholeCase;
    onsignedout: () => void;
    /** Back to the list, which is read again when something may have changed. */
    onback: (changed: boolean) => Promise<void>;
  }

  let { session, login, desk, first, onsignedout, onback }: Props = $props();

  let shown = $state.raw(untrack(() => first));
  let note = $state('');
  let message = $state('');
  let blockContent = $state(true);
  let errors = $state.raw<FieldErrors>({});
  /** The question before the site is taken down or deleted, or before its owner is banned. */
  let asking = $state<'take-down' | 'delete' | 'ban' | undefined>();
  let field = $state<HTMLElement | undefined>();

  const DONE = {
    close: 'reports.doneClosed',
    'take-down': 'reports.doneTakenDown',
    delete: 'reports.doneDeleted',
  } as const;

  const site = $derived(shown.site);
  const blocked = $derived(site?.blockedSince);

  async function ask(now: typeof asking): Promise<void> {
    asking = now;
    await desk.arrive();
  }

  /** Shows what is wrong with the texts and goes to the first of them; whether there is something. */
  async function complain(found: FieldErrors): Promise<boolean> {
    errors = found;
    const name = firstOf(found);
    if (name === undefined) {
      return false;
    }
    asking = undefined;
    await tick();
    field?.querySelector<HTMLElement>(`[name="${name}"]`)?.focus();
    return true;
  }

  /** What is wrong with the texts before a measure. */
  const faults = (measure: typeof asking): FieldErrors =>
    measure === 'delete' && note.trim() === ''
      ? { note: (): string => t('reports.noteMissing') }
      : // Nobody reads a message next to a site that is gone.
        tooLong(measure === 'take-down' ? { note, owner_message: message } : { note });

  async function prepare(measure: 'take-down' | 'delete'): Promise<void> {
    desk.clear();
    if (!(await complain(faults(measure)))) {
      await ask(measure);
    }
  }

  /** The case is another one now: shows it as it is, and says why nothing was done. */
  async function again(why: () => string): Promise<void> {
    const answer = await readCase(session, shown.id);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      shown = answer.found;
      desk.notice = why;
      await ask(undefined);
    } else {
      await desk.stop(answer, {});
      await onback(false);
    }
  }

  async function handle(measure: 'take-down' | 'delete' | undefined): Promise<void> {
    if (await complain(faults(measure))) {
      return;
    }
    const deleteSite = measure === 'delete';
    const choice = {
      takeDown: measure !== undefined,
      note,
      blockContent,
      message: deleteSite ? '' : message,
      deleteSite,
    };
    const { address } = shown;
    const answer = await handleCase(session, shown, choice);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await onback(true);
      desk.result = (): string => t(DONE[measure ?? 'close'], { address });
    } else if (answer.kind === 'still-served') {
      await onback(true);
      desk.notice = (): string => t('list.stillServed');
    } else if (answer.kind === 'fields') {
      await complain(refusedTexts(answer.fields) ?? { note: () => t('reports.noteWrong') });
    } else if (answer.kind === 'changed') {
      await again(() => t('reports.newer'));
    } else if (answer.kind === 'conflict') {
      await again(() => t('reports.conflict'));
    } else {
      await desk.stop(answer, { unreachable: () => t('reports.unsure') });
      if (answer.kind === 'gone') {
        await onback(false);
      }
    }
  }
</script>

{#if asking === 'ban' && site?.owner !== undefined}
  <BanStep
    {session}
    {desk}
    {login}
    found={shown}
    owner={site.owner}
    {onsignedout}
    oncancel={() => void ask(undefined)}
    {onback}
  />
{:else if asking === 'take-down' || asking === 'delete'}
  {@const measure = asking}
  {@const { address } = shown}
  <Ask
    {desk}
    title={measure === 'delete'
      ? t('reports.askDelete', { address })
      : t('reports.askTakeDown', { address })}
    what={t(measure === 'delete' ? 'reports.whatDelete' : 'reports.whatTakeDown')}
    action={t(measure === 'delete' ? 'reports.delete' : 'reports.takeDown')}
    onconfirm={() => handle(measure)}
    oncancel={() => void ask(undefined)}
  />
{:else}
  <Step {desk} title={t('reports.one', { address: shown.address })}>
    {#if site === undefined}
      <p>{t('reports.goneSite')}</p>
    {:else}
      <dl>
        {#if site.address !== shown.address}
          <dt>{t('reports.moved')}</dt>
          <dd>{site.address}</dd>
        {/if}
        <dt>{t('reports.owner')}</dt>
        <dd>{site.owner ?? t('reports.nobody')}</dd>
        <dt>{t('reports.visibility')}</dt>
        <dd>{whoText(site)}</dd>
        <dt>{t('reports.state')}</dt>
        <dd>
          {blocked === undefined
            ? t(STATE_TEXTS[site.state])
            : t('reports.state.blocked', { date: whenText(blocked) })}
        </dd>
      </dl>
      <p>{t('reports.careful')}</p>
    {/if}
    <h3>{t('reports.list')}</h3>
    <ol>
      {#each shown.reports as { reason, at, note: words }, index (index)}
        <li>
          <strong>
            {t('reports.entry', { reason: t(REASON_TEXTS[reason]), date: whenText(at) })}
          </strong>
          {#if words === ''}
            <span>{t('reports.noNote')}</span>
          {:else}
            <blockquote dir="auto">{words}</blockquote>
          {/if}
        </li>
      {/each}
    </ol>
    {#if shown.notKept > 0}
      <p>
        {t('reports.notKept', { count: shown.notKept })}
        {t('reports.allReasons', {
          reasons: reasonsText(shown.reasons),
        })}
      </p>
    {/if}
    {#if shown.appeal !== undefined}
      <Said appeal={shown.appeal} />
    {/if}
    {#if shown.ban !== undefined}
      <p class="words" dir="auto">
        {t('reports.banned', { date: whenText(shown.ban.at), reason: shown.ban.reason })}
      </p>
    {/if}
    {#if shown.handling !== undefined}
      {@const { at, note: words } = shown.handling}
      <p>
        {t('reports.handledAt', { result: outcomeText(shown.handling), date: whenText(at) })}
      </p>
      {#if words !== ''}
        <p class="words" dir="auto">{t('reports.itsNote', { note: words })}</p>
      {/if}
    {:else}
      <div class="fields" bind:this={field}>
        <Textarea
          keepHint
          label={t('reports.note')}
          hint={t('reports.noteHint', { max: MAX_NOTE })}
          name="note"
          rows={3}
          error={errors['note']?.() ?? ''}
          oninput={() => {
            errors = { ...errors, note: undefined };
          }}
          bind:value={note}
        />
        {#if site !== undefined && blocked === undefined}
          <Textarea
            keepHint
            label={t('reports.message')}
            hint={t('reports.messageHint', { max: MAX_MESSAGE })}
            name="owner_message"
            rows={2}
            error={errors['owner_message']?.() ?? ''}
            oninput={() => {
              errors = { ...errors, owner_message: undefined };
            }}
            bind:value={message}
          />
          <Checkbox
            label={t('reports.blockContent')}
            hint={t('reports.blockContentHint')}
            name="block_content"
            bind:checked={blockContent}
          />
        {/if}
      </div>
      <div class="actions">
        {#if site !== undefined && blocked === undefined}
          <Button
            variant="danger"
            disabled={desk.working}
            onclick={() => void prepare('take-down')}
          >
            {t('reports.takeDown')}
          </Button>
        {/if}
        {#if site !== undefined}
          <Button variant="danger" disabled={desk.working} onclick={() => void prepare('delete')}>
            {t('reports.delete')}
          </Button>
        {/if}
        <Button
          variant="secondary"
          disabled={desk.working}
          onclick={() => {
            desk.clear();
            void desk.run(() => handle(undefined));
          }}
        >
          {t('reports.close')}
        </Button>
      </div>
    {/if}
    <div class="actions">
      {#if site?.owner !== undefined && shown.ban === undefined}
        <Button
          variant="secondary"
          disabled={desk.working}
          onclick={() => {
            desk.clear();
            void ask('ban');
          }}
        >
          {t('reports.ban')}
        </Button>
      {/if}
      <Button
        variant="secondary"
        disabled={desk.working}
        onclick={() => {
          desk.clear();
          void desk.run(() => onback(true));
        }}
      >
        {t('reports.back')}
      </Button>
    </div>
  </Step>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--k-space-2) var(--k-space-4);
    margin: 0;
  }

  dt,
  span {
    color: var(--k-fg-muted);
  }

  dd,
  h3,
  blockquote {
    margin: 0;
  }

  h3 {
    font-size: var(--k-text-lg);
    font-weight: 500;
  }

  ol {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-4);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-1);
    max-width: var(--k-prose-measure);
  }

  strong {
    font-weight: 500;
  }

  blockquote,
  .words {
    white-space: pre-wrap;
  }

  blockquote {
    padding-inline-start: var(--k-space-4);
    border-inline-start: var(--k-border-w) solid var(--k-border);
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    max-width: var(--k-width-form);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
