<script lang="ts">
  import { Button, Table } from '@mozra-the-great/kern';
  import { amountText } from '../../account/amount.ts';
  import { Desk } from '../../account/desk/desk.svelte.ts';
  import DeskFrame from '../../account/desk/DeskFrame.svelte';
  import Step from '../../account/desk/Step.svelte';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/admin.ts';
  import { readLimits, type AccountLimits } from '../limits.ts';
  import LimitsStep from '../limits/LimitsStep.svelte';
  import type { AdminPageProps } from '../pages.ts';
  import {
    hasOwnLimits,
    isOver,
    mostBytes,
    readDisk,
    readUsage,
    type AccountUsage,
    type Disk,
  } from '../usage.ts';

  /** What the accounts use of their storage, the most first, and the room on the disk. */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  type Phase = 'list' | { readonly login: string; readonly limits: AccountLimits };

  let phase = $state.raw<Phase>('list');
  let disk = $state.raw<Disk | undefined>();
  /** Where the pages before this one ended: the last one is the start of this page. */
  let starts = $state.raw<readonly string[]>([]);
  let next = $state<string | undefined>();

  const desk = new Desk<AccountUsage>(
    async () => {
      const [found, room] = await Promise.all([
        readUsage(session, starts.at(-1)),
        readDisk(session),
      ]);
      next = found.kind === 'read' ? found.next : undefined;
      disk = room;
      return found;
    },
    () => ({ onsignedout, onforbidden }),
  );

  async function turn(to: readonly string[]): Promise<void> {
    desk.clear();
    starts = to;
    await desk.load();
    await desk.arrive();
  }

  async function openLimits(login: string): Promise<void> {
    desk.clear();
    const answer = await readLimits(session, login);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'read') {
      phase = { login, limits: answer.limits };
      await desk.arrive();
    } else {
      await desk.stop(answer, {});
    }
  }

  /** Back to the list, which has other numbers now. */
  async function back(): Promise<void> {
    await desk.load();
    phase = 'list';
    await desk.arrive();
  }

  function diskText({ hosting, free, reserve, full }: Disk): string {
    if (!hosting) {
      return t('admin.usage.noHosting');
    }
    if (free === undefined) {
      return t('admin.usage.diskUnknown');
    }
    const room = t('admin.usage.free', { free: amountText(free) });
    if (full) {
      return `${room} ${t('admin.usage.full', { reserve: amountText(reserve) })}`;
    }
    return `${room} ${
      reserve === 0
        ? t('admin.usage.noReserve')
        : t('admin.usage.reserve', { reserve: amountText(reserve) })
    }`;
  }

  function limitsText(account: AccountUsage): string {
    const own = t(hasOwnLimits(account) ? 'admin.usage.own' : 'admin.usage.instance');
    return isOver(account) ? t('admin.usage.over', { limits: own }) : own;
  }
</script>

<DeskFrame {desk}>
  {#snippet children(items: readonly AccountUsage[])}
    {#if phase === 'list'}
      <p>{disk === undefined ? t('admin.usage.diskUnknown') : diskText(disk)}</p>
      <Step
        {desk}
        title={starts.length === 0
          ? t('admin.usage.list')
          : t('admin.usage.page', { page: starts.length + 1 })}
      >
        <p>{t('admin.usage.order')}</p>
        <Table
          stack
          caption={t('admin.usage.list')}
          captionHidden
          empty={t('admin.usage.none')}
          columns={[
            { key: 'login', label: t('admin.service.login'), rowHeader: true },
            { key: 'storage', label: t('admin.usage.storage') },
            { key: 'sites', label: t('admin.limits.sites') },
            { key: 'limits', label: t('admin.limits.open') },
            { key: 'action', label: t('list.actions'), labelHidden: true },
          ]}
          rows={items.map((account) => ({
            login: account.login,
            storage: t('admin.usage.of', {
              used: amountText(account.limits.bytes),
              most: amountText(mostBytes(account.limits)),
            }),
            sites: t('admin.usage.of', {
              used: i18n.number(account.limits.sites),
              most: i18n.number(account.limits.now.sites),
            }),
            limits: limitsText(account),
            action: '',
          }))}
        >
          {#snippet cell({ row, column, value })}
            {#if column.key === 'action'}
              <Button
                variant="secondary"
                size="sm"
                aria-label={t('admin.limits.of', { login: row.login })}
                onclick={() => void desk.run(() => openLimits(row.login))}
              >
                {t('admin.limits.open')}
              </Button>
            {:else}
              {value}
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
              {t('admin.people.previous')}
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
              {t('admin.people.next')}
            </Button>
          </div>
        {/if}
      </Step>
    {:else}
      <LimitsStep {desk} {session} login={phase.login} limits={phase.limits} onback={back} />
    {/if}
  {/snippet}
</DeskFrame>

<style>
  p {
    margin: 0;
    max-width: var(--k-prose-measure);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
