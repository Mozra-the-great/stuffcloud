<script lang="ts">
  import { Button, Table } from '@mozra-the-great/kern';
  import { untrack } from 'svelte';
  import Ask from '../../account/desk/Ask.svelte';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import Step from '../../account/desk/Step.svelte';
  import type { SessionStore } from '../../account/session.ts';
  import { i18n } from '../../i18n/index.ts';
  import { t } from '../../i18n/pages/zones.ts';
  import { readHeldNames, releaseName, type HeldName, type HeldNames } from '../held-names.ts';
  import type { Zone } from '../zones.ts';

  /** The names of deleted sites that are kept in a zone, and the question before one is released (#457). */
  interface Props {
    session: SessionStore;
    desk: Desk<Zone>;
    domain: string;
    /** The first page of them. */
    first: HeldNames;
    onback: () => void;
  }

  let { session, desk, domain, first, onback }: Props = $props();

  let names = $state.raw(untrack(() => first.items));
  let next = $state.raw(untrack(() => first.next));
  /** The name that is about to be released. */
  let asked = $state.raw<HeldName | undefined>();

  async function ask(held: HeldName | undefined): Promise<void> {
    asked = held;
    await desk.arrive();
  }

  async function more(): Promise<void> {
    const found = await readHeldNames(session, domain, next);
    if (desk.closed()) {
      return;
    }
    if (found.kind === 'read') {
      names = [...names, ...found.items];
      next = found.next;
      desk.result = (): string => t('zones.heldMore', { count: found.items.length });
    } else {
      await desk.stop(found, {});
    }
  }

  async function release({ name, address }: HeldName): Promise<void> {
    const answer = await releaseName(session, domain, name);
    if (desk.closed()) {
      return;
    }
    if (answer.kind === 'done' || answer.kind === 'gone') {
      names = names.filter((one) => one.name !== name);
      desk.result = (): string =>
        t(answer.kind === 'done' ? 'zones.released' : 'zones.releasedBefore', { address });
      await ask(undefined);
    } else {
      await desk.stop(answer, { unreachable: () => t('zones.releaseUnsure') });
    }
  }
</script>

{#if asked !== undefined}
  {@const held = asked}
  <Ask
    {desk}
    title={t('zones.askRelease', { address: held.address })}
    what={t('zones.whatRelease')}
    action={t('zones.release')}
    onconfirm={() => release(held)}
    oncancel={() => void ask(undefined)}
  />
{:else}
  <Step {desk} title={t('zones.heldOne', { domain })}>
    <p>{t('zones.heldWhat')}</p>
    <Table
      stack
      caption={t('zones.held')}
      captionHidden
      empty={t('zones.heldEmpty')}
      columns={[
        { key: 'address', label: t('zones.site'), rowHeader: true },
        { key: 'owner', label: t('zones.heldFor') },
        { key: 'until', label: t('zones.heldUntil') },
        { key: 'held', label: t('list.actions'), labelHidden: true },
      ]}
      rows={names.map((held) => ({
        address: held.address,
        owner: held.owner ?? t('zones.heldForNobody'),
        until: i18n.date(held.until, { dateStyle: 'medium' }),
        held,
      }))}
    >
      {#snippet cell({ row, column, value })}
        {#if column.key === 'held'}
          {@const held: HeldName = row.held}
          <Button
            variant="secondary"
            size="sm"
            disabled={desk.working}
            aria-label={t('zones.releaseOne', { address: held.address })}
            onclick={() => {
              desk.clear();
              void ask(held);
            }}
          >
            {t('zones.release')}
          </Button>
        {:else}
          {value}
        {/if}
      {/snippet}
    </Table>
    <div>
      {#if next !== undefined}
        <Button
          variant="secondary"
          disabled={desk.working}
          onclick={() => {
            desk.clear();
            void desk.run(more);
          }}
        >
          {t('zones.heldShowMore')}
        </Button>
      {/if}
      <Button variant="secondary" disabled={desk.working} onclick={onback}>
        {t('zones.backToList')}
      </Button>
    </div>
  </Step>
{/if}

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
