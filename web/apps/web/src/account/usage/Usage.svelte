<script lang="ts">
  import { Button, Table } from '@mozra-the-great/kern';
  import '../../app/pages/page.css';
  import { getNavigate } from '../../app/context.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t, type UsageKey } from '../../i18n/pages/usage.ts';
  import { amountText } from '../amount.ts';
  import { Desk } from '../desk/desk.svelte.ts';
  import DeskFrame from '../desk/DeskFrame.svelte';
  import type { ListResult } from '../desk/lists.ts';
  import Step from '../desk/Step.svelte';
  import { failureText } from '../failure.ts';
  import { ACCOUNT_PATH, loginPath, USAGE_PATH } from '../paths.ts';
  import { sharedSession, type SessionStore } from '../session.ts';
  import Blocked from './Blocked.svelte';
  import {
    readSites,
    readWhole,
    storageOfSite,
    type Files,
    type OwnSite,
    type SiteState,
    type Whole,
  } from './usage.ts';

  /** What the own sites use, and what the account may use (#50, ADR 0062). */
  interface Props {
    session?: SessionStore;
  }

  let { session = sharedSession() }: Props = $props();

  const STATE_TEXTS: Readonly<Record<SiteState, UsageKey>> = {
    draft: 'usage.state.draft',
    published: 'usage.state.published',
    expired: 'usage.state.expired',
    unpublished: 'usage.state.unpublished',
  };

  const navigate = getNavigate();
  let whole = $state.raw<Whole | undefined>();
  let unreadable = $state(0);
  let forbidden = $state(false);
  /** Where the pages before this one ended: the last one is the start of this page. */
  let starts = $state.raw<readonly number[]>([]);
  let next = $state<number | undefined>();

  async function read(): Promise<ListResult<OwnSite>> {
    const view = await session.read();
    if (view === undefined) {
      return { kind: 'unreachable' };
    }
    if (view.kind !== 'signed-in') {
      return { kind: 'signed-out' };
    }
    const [all, sites] = await Promise.all([readWhole(session), readSites(session, starts.at(-1))]);
    if (sites.kind !== 'read') {
      return sites;
    }
    if (all === undefined) {
      return { kind: 'unreachable' };
    }
    whole = all;
    ({ next, unreadable } = sites);
    return sites;
  }

  const desk = new Desk<OwnSite>(read, () => ({
    onsignedout: () => {
      navigate(loginPath(USAGE_PATH), { replace: true });
    },
    onforbidden: () => {
      forbidden = true;
    },
  }));

  /** The blocked site that is looked at. */
  let open = $state.raw<OwnSite | undefined>();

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

  const filesText = ({ bytes, files }: Files): string =>
    t('usage.files', { size: amountText(bytes), count: files });
</script>

<section class="page">
  <h1 class="page-title">{t('usage.title')}</h1>
  {#if forbidden}
    <p role="alert">{failureText({ kind: 'refused' })}</p>
  {:else}
    <DeskFrame {desk}>
      {#snippet children(items: readonly OwnSite[])}
        {#if open !== undefined}
          <Blocked {session} {desk} site={open} onback={back} />
        {:else if whole !== undefined}
          {@const { site, entryBytes } = whole}
          <dl>
            <dt>{t('usage.storage')}</dt>
            <dd>
              {t('usage.of', { used: amountText(whole.bytes), most: amountText(whole.mostBytes) })}
            </dd>
            <dt>{t('usage.sites')}</dt>
            <dd>
              {t('usage.of', {
                used: i18n.number(whole.sites),
                most: i18n.number(whole.mostSites),
              })}
            </dd>
            <dt>{t('usage.perSite')}</dt>
            <dd>
              {t('usage.perSiteText', {
                size: amountText(site.bytes),
                files: site.files,
                folders: site.folders,
              })}
            </dd>
          </dl>
          {#if whole.bytes > whole.mostBytes || whole.sites > whole.mostSites}
            <p>{t('usage.over')}</p>
          {/if}
          <p class="hint">{t('usage.counting', { bytes: entryBytes })}</p>
          <Step
            {desk}
            title={starts.length === 0
              ? t('usage.list')
              : t('usage.page', { page: starts.length + 1 })}
          >
            {#if unreadable > 0}
              <p>{t('usage.unreadable', { count: unreadable })}</p>
            {/if}
            {#if items.some((one) => one.blocked)}
              <p>{t('usage.blocked')}</p>
            {/if}
            <Table
              stack
              caption={t('usage.list')}
              captionHidden
              empty={t('usage.none')}
              columns={[
                { key: 'address', label: t('usage.address'), rowHeader: true },
                { key: 'state', label: t('usage.state') },
                { key: 'online', label: t('usage.version') },
                { key: 'coming', label: t('usage.newVersion') },
                { key: 'counts', label: t('usage.counts') },
                ...(items.some((one) => one.blocked)
                  ? [{ key: 'site' as const, label: t('list.actions'), labelHidden: true }]
                  : []),
              ]}
              rows={items.map((one) => ({
                address: one.address,
                state: t(one.blocked ? 'usage.state.blocked' : STATE_TEXTS[one.state]),
                online: one.state === 'draft' ? t('usage.noVersion') : filesText(one.files),
                coming: one.version === undefined ? t('usage.noVersion') : filesText(one.version),
                counts: amountText(storageOfSite(one, entryBytes)),
                site: one,
              }))}
            >
              {#snippet cell({ row, column, value })}
                {#if column.key !== 'site'}
                  {value}
                {:else if row.site.blocked}
                  <Button
                    variant="secondary"
                    size="sm"
                    aria-label={t('usage.viewBlock', { address: row.address })}
                    onclick={() => {
                      desk.clear();
                      open = row.site;
                      void desk.arrive();
                    }}
                  >
                    {t('usage.view')}
                  </Button>
                {/if}
              {/snippet}
            </Table>
            {#if starts.length > 0 || next !== undefined}
              <div class="actions">
                <Button
                  variant="secondary"
                  disabled={starts.length === 0}
                  onclick={() => void desk.run(() => turn(starts.slice(0, -1)))}
                >
                  {t('usage.previous')}
                </Button>
                <Button
                  variant="secondary"
                  disabled={next === undefined}
                  onclick={() =>
                    void desk.run(async () => {
                      if (next !== undefined) {
                        await turn([...starts, next]);
                      }
                    })}
                >
                  {t('usage.next')}
                </Button>
              </div>
            {/if}
          </Step>
        {/if}
      {/snippet}
    </DeskFrame>
  {/if}
  <p class="hint"><a href={ACCOUNT_PATH}>{t('usage.back')}</a></p>
</section>

<style>
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--k-space-2) var(--k-space-4);
    margin: 0;
  }

  dt {
    color: var(--k-fg-muted);
  }

  dd {
    margin: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
