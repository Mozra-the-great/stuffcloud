<script lang="ts">
  import { Button, Table } from '@mozra-the-great/kern';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { t } from '../../i18n/pages/reports.ts';
  import type { AdminPageProps } from '../pages.ts';
  import { readBlocked, releaseSite, type ReportedSite, type Start } from '../reports.ts';
  import { STATE_TEXTS, whenText } from './texts.ts';
  import Turn from './Turn.svelte';

  /** The sites that a moderator took down, and the end of that (#55, ADR 0082). */
  type Props = Pick<AdminPageProps, 'session' | 'onsignedout' | 'onforbidden'>;

  let { session, onsignedout, onforbidden }: Props = $props();

  /** The site that is about to be released. */
  let asked = $state.raw<ReportedSite | undefined>();
  let starts = $state.raw<readonly number[]>([]);
  let next = $state<Start>();
  let unreadable = $state(0);

  const desk = new Desk<ReportedSite>(
    async () => {
      const found = await readBlocked(session, starts.at(-1));
      if (found.kind === 'read') {
        ({ next, unreadable } = found);
      }
      return found;
    },
    () => ({ onsignedout, onforbidden }),
  );

  async function ask(site: ReportedSite | undefined): Promise<void> {
    asked = site;
    await desk.arrive();
  }

  async function turn(to: readonly number[]): Promise<void> {
    desk.clear();
    starts = to;
    await desk.load();
    await desk.arrive();
  }

  async function release(site: ReportedSite): Promise<void> {
    const answer = await releaseSite(session, site);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done') {
      await desk.load();
      desk.result = (): string => t('reports.released', { address: site.address });
    } else {
      await desk.stop(answer, { unreachable: () => t('reports.unsure') });
    }
    if (answer.kind === 'done' || answer.kind === 'changed' || answer.kind === 'gone') {
      await ask(undefined);
    }
  }
</script>

<DeskFrame {desk}>
  {#snippet children(items: readonly ReportedSite[])}
    {#if asked !== undefined}
      {@const site = asked}
      <Ask
        {desk}
        title={t('reports.askRelease', { address: site.address })}
        what={t('reports.whatRelease')}
        action={t('reports.release')}
        onconfirm={() => release(site)}
        oncancel={() => void ask(undefined)}
      />
    {:else}
      <Step
        {desk}
        title={starts.length === 0
          ? t('reports.blocked')
          : t('reports.page', { list: t('reports.blocked'), page: starts.length + 1 })}
      >
        <p>{t('reports.blockedWhat')}</p>
        {#if unreadable > 0}
          <p>{t('reports.unreadable', { count: unreadable })}</p>
        {/if}
        <Table
          stack
          caption={t('reports.blocked')}
          captionHidden
          empty={t('reports.blockedEmpty')}
          columns={[
            { key: 'address', label: t('reports.site'), rowHeader: true },
            { key: 'owner', label: t('reports.owner') },
            { key: 'state', label: t('reports.state') },
            { key: 'since', label: t('reports.blockedSince') },
            { key: 'site', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((site) => ({
            address: site.address,
            owner: site.owner ?? t('reports.nobody'),
            state: t(STATE_TEXTS[site.state]),
            since: whenText(site.blockedSince),
            site,
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key === 'site'}
              {@const site: ReportedSite = row.site}
              <Button
                variant="secondary"
                size="sm"
                disabled={desk.working}
                aria-label={t('reports.releaseOne', { address: site.address })}
                onclick={() => {
                  desk.clear();
                  void ask(site);
                }}
              >
                {t('reports.release')}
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
