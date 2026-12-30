<script lang="ts">
  import { Button } from '@mozra-the-great/kern';
  import { t, type ReportsKey } from '../../i18n/pages/reports.ts';
  import type { AdminPageProps } from '../pages.ts';
  import BlockedSites from '../reports/BlockedSites.svelte';
  import Cases from '../reports/Cases.svelte';

  /** What visitors reported about sites, for moderators (#55, ADR 0082): one of three lists at a time. */
  let { session, onsignedout, onforbidden }: AdminPageProps = $props();

  type View = 'open' | 'handled' | 'blocked';

  const VIEWS: readonly { readonly id: View; readonly text: ReportsKey }[] = [
    { id: 'open', text: 'reports.open' },
    { id: 'handled', text: 'reports.handled' },
    { id: 'blocked', text: 'reports.blocked' },
  ];

  let view = $state<View>('open');
</script>

<div role="group" aria-label={t('reports.views')}>
  {#each VIEWS as { id, text } (id)}
    <Button
      variant={view === id ? 'primary' : 'secondary'}
      aria-pressed={view === id}
      onclick={() => {
        view = id;
      }}
    >
      {t(text)}
    </Button>
  {/each}
</div>
{#key view}
  {#if view === 'blocked'}
    <BlockedSites {session} {onsignedout} {onforbidden} />
  {:else}
    <Cases {session} {onsignedout} {onforbidden} state={view} />
  {/if}
{/key}

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
