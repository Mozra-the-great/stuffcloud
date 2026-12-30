<script lang="ts">
  import { Button, Textarea } from '@mozra-the-great/kern';
  import { tick, untrack } from 'svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import { handleCase, MAX_NOTE, readCase, type Case, type WholeCase } from '../reports.ts';
  import { outcomeText, REASON_TEXTS, reasonsText, STATE_TEXTS, whenText, whoText } from './texts.ts';

  /**
   * What was reported about one site, and what a moderator can do about it (#55, ADR 0082). The notes come from
   * strangers: they are shown as text and nothing in them is a link, and neither is the address of the site.
   */
  interface Props {
    session: SessionStore;
    desk: Desk<Case>;
    first: WholeCase;
    /** Back to the list, which is read again when something may have changed. */
    onback: (changed: boolean) => Promise<void>;
  }

  let { session, desk, first, onback }: Props = $props();

  let shown = $state.raw(untrack(() => first));
  let note = $state('');
  let error = $state.raw<(() => string) | undefined>();
  /** The question before the site is taken down. */
  let asking = $state(false);
  let field = $state<HTMLElement | undefined>();

  const site = $derived(shown.site);
  const blocked = $derived(site?.blockedSince);

  async function ask(now: boolean): Promise<void> {
    asking = now;
    await desk.arrive();
  }

  async function complain(what: () => string): Promise<void> {
    asking = false;
    error = what;
    await tick();
    field?.querySelector('textarea')?.focus();
  }

  const isLong = (): boolean => [...note].length > MAX_NOTE;
  const tooLong = (): string => t('reports.noteLong', { max: MAX_NOTE });

  /** The case is another one now: shows it as it is, and says why nothing was done. */
  async function again(why: () => string): Promise<void> {
    const answer = await readCase(session, shown.id);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      shown = answer.found;
      desk.notice = why;
      await ask(false);
    } else {
      await desk.stop(answer, {});
      await onback(false);
    }
  }

  async function handle(takeDown: boolean): Promise<void> {
    if (isLong()) {
      await complain(tooLong);
      return;
    }
    const { address } = shown;
    const answer = await handleCase(session, shown, takeDown, note);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await onback(true);
      desk.result = (): string =>
        t(takeDown ? 'reports.doneTakenDown' : 'reports.doneClosed', { address });
    } else if (answer.kind === 'still-served') {
      await onback(true);
      desk.notice = (): string => t('list.stillServed');
    } else if (answer.kind === 'fields') {
      await complain(() => t('reports.noteWrong'));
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

{#if asking}
  <Ask
    {desk}
    title={t('reports.askTakeDown', { address: shown.address })}
    what={t('reports.whatTakeDown')}
    action={t('reports.takeDown')}
    onconfirm={() => handle(true)}
    oncancel={() => void ask(false)}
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
      <p>{t('reports.notKept', { count: shown.notKept })} {t('reports.allReasons', {
          reasons: reasonsText(shown.reasons),
        })}</p>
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
      <div bind:this={field}>
        <Textarea
          keepHint
          label={t('reports.note')}
          hint={t('reports.noteHint', { max: MAX_NOTE })}
          name="note"
          rows={3}
          error={error?.() ?? ''}
          oninput={() => {
            error = undefined;
          }}
          bind:value={note}
        />
      </div>
      <div class="actions">
        {#if site !== undefined && blocked === undefined}
          <Button
            variant="danger"
            disabled={desk.working}
            onclick={() => {
              desk.clear();
              void (isLong() ? complain(tooLong) : ask(true));
            }}
          >
            {t('reports.takeDown')}
          </Button>
        {/if}
        <Button
          variant="secondary"
          disabled={desk.working}
          onclick={() => {
            desk.clear();
            void desk.run(() => handle(false));
          }}
        >
          {t('reports.close')}
        </Button>
      </div>
    {/if}
    <div class="actions">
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

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
