<script lang="ts">
  import { Button, Table } from '@mozra-the-great/kern';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import type { AdminPageProps } from '../pages.ts';
  import {
    readCase,
    readCases,
    type Case,
    type CaseState,
    type Intake,
    type Start,
    type WholeCase,
  } from '../reports.ts';
  import CaseStep from './CaseStep.svelte';
  import { outcomeText, reasonsText, whenText } from './texts.ts';
  import Turn from './Turn.svelte';

  /** The reported sites that wait, or those that somebody has dealt with (#55, ADR 0082). */
  interface Props extends Pick<
    AdminPageProps,
    'session' | 'login' | 'onsignedout' | 'onforbidden'
  > {
    state: CaseState;
  }

  let { session, login, onsignedout, onforbidden, state: which }: Props = $props();

  let open = $state.raw<WholeCase | undefined>();
  let intake = $state<Intake>('on');
  let starts = $state.raw<readonly number[]>([]);
  let next = $state<Start>();

  const desk = new Desk<Case>(
    async () => {
      const found = await readCases(session, which, starts.at(-1));
      if (found.kind === 'read') {
        ({ next, intake } = found);
      }
      return found;
    },
    () => ({ onsignedout, onforbidden }),
  );

  const list = $derived(t(which === 'open' ? 'reports.open' : 'reports.handled'));

  async function turn(to: readonly number[]): Promise<void> {
    desk.clear();
    starts = to;
    await desk.load();
    await desk.arrive();
  }

  async function view(id: number): Promise<void> {
    desk.clear();
    const answer = await readCase(session, id);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      open = answer.found;
      await desk.arrive();
    } else {
      await desk.stop(answer, {});
    }
  }

  async function back(changed: boolean): Promise<void> {
    if (changed) {
      await desk.load();
    }
    open = undefined;
    await desk.arrive();
  }
</script>

<DeskFrame {desk}>
  {#snippet children(items: readonly Case[])}
    {#if open !== undefined}
      <CaseStep {session} {login} {desk} first={open} {onsignedout} onback={back} />
    {:else}
      <Step
        {desk}
        title={starts.length === 0 ? list : t('reports.page', { list, page: starts.length + 1 })}
      >
        <p>{t(which === 'open' ? 'reports.openWhat' : 'reports.handledWhat')}</p>
        {#if intake !== 'on'}
          <p><strong>{t(intake === 'off' ? 'reports.off' : 'reports.failing')}</strong></p>
        {/if}
        <Table
          stack
          caption={list}
          captionHidden
          empty={t(which === 'open' ? 'reports.openEmpty' : 'reports.handledEmpty')}
          columns={[
            { key: 'address', label: t('reports.site'), rowHeader: true },
            { key: 'reasons', label: t('reports.reasons') },
            { key: 'count', label: t('reports.count') },
            { key: 'first', label: t('reports.first') },
            ...(which === 'open' ? [] : [{ key: 'outcome' as const, label: t('reports.outcome') }]),
            { key: 'id' as const, label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((one) => ({
            address: one.address,
            reasons: reasonsText(one.reasons),
            count: i18n.number(one.count),
            first: whenText(one.first),
            outcome: outcomeText(one.handling),
            id: one.id,
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key === 'id'}
              <Button
                variant="secondary"
                size="sm"
                disabled={desk.working}
                aria-label={t('reports.viewOne', { address: row.address })}
                onclick={() => void desk.run(() => view(row.id))}
              >
                {t('reports.view')}
              </Button>
            {:else}
              {value}
            {/if}
          {/snippet}
        </Table>
        <Turn {desk} {starts} {next} onturn={turn} />
      </Step>
    {/if}
  {/snippet}
</DeskFrame>
