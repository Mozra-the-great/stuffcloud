<script lang="ts">
  import { Button, Checkbox, Table } from '@mozra-the-great/kern';
  import Ask from '../../account/desk/Ask.svelte';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { t } from '../../i18n/pages/reports.ts';
  import type { AdminPageProps } from '../pages.ts';
  import {
    readBlock,
    readBlocked,
    releaseSite,
    type Block,
    type ReportedSite,
    type Start,
  } from '../reports.ts';
  import BlockStep from './BlockStep.svelte';
  import { STATE_TEXTS, whenText } from './texts.ts';
  import Turn from './Turn.svelte';

  /** The sites that a moderator took down, and the end of that (#55, ADR 0082 and 0084). */
  type Props = Pick<AdminPageProps, 'session' | 'onsignedout' | 'onforbidden'>;

  let { session, onsignedout, onforbidden }: Props = $props();

  /** The site that is about to be released. */
  let asked = $state.raw<ReportedSite | undefined>();
  /** The block that is looked at; `new`: a site that is about to be blocked. */
  let open = $state.raw<Block | 'new' | undefined>();
  let onlyAppealed = $state(false);
  let starts = $state.raw<readonly number[]>([]);
  let next = $state<Start>();
  let unreadable = $state(0);

  const desk = new Desk<ReportedSite>(
    async () => {
      const found = await readBlocked(session, starts.at(-1), onlyAppealed);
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

  async function view(site: ReportedSite): Promise<void> {
    desk.clear();
    const answer = await readBlock(session, site.id);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      open = answer.block;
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
    {:else if open !== undefined}
      <BlockStep {session} {desk} block={open === 'new' ? undefined : open} onback={back} />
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
        <div>
          <Button
            variant="secondary"
            disabled={desk.working}
            onclick={() => {
              desk.clear();
              open = 'new';
              void desk.arrive();
            }}
          >
            {t('reports.blockNew')}
          </Button>
        </div>
        <Checkbox
          label={t('reports.onlyAppealed')}
          name="appealed"
          bind:checked={
            () => onlyAppealed,
            (on: boolean) => {
              onlyAppealed = on;
              starts = [];
              desk.clear();
              void desk.load();
            }
          }
        />
        <Table
          stack
          caption={t('reports.blocked')}
          captionHidden
          empty={t(onlyAppealed ? 'reports.appealedEmpty' : 'reports.blockedEmpty')}
          columns={[
            { key: 'address', label: t('reports.site'), rowHeader: true },
            { key: 'owner', label: t('reports.owner') },
            { key: 'state', label: t('reports.state') },
            { key: 'since', label: t('reports.blockedSince') },
            { key: 'appealed', label: t('reports.appealed') },
            { key: 'site', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((site) => ({
            address: site.address,
            owner: site.owner ?? t('reports.nobody'),
            state: t(STATE_TEXTS[site.state]),
            since: whenText(site.blockedSince),
            appealed: whenText(site.appealedAt),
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
                aria-label={t('reports.detailsOne', { address: site.address })}
                onclick={() => void desk.run(() => view(site))}
              >
                {t('reports.details')}
              </Button>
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
