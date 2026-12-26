<script lang="ts" generics="Item">
  import { Button, StatusMessage } from '@mozra-the-great/kern';
  import { onMount, type Snippet } from 'svelte';
  import { t } from '../../i18n/pages/tokens.ts';
  import type { Desk } from './desk.svelte.ts';

  /** What every page with a list looks like: loading, no list, the page itself, and what it says. */
  interface Props {
    desk: Desk<Item>;
    children: Snippet<[items: readonly Item[]]>;
  }

  let { desk, children }: Props = $props();

  onMount(() => {
    void desk.load();
    return (): void => {
      desk.close();
    };
  });
</script>

<div class="desk">
  {#if desk.items !== undefined}
    {@render children(desk.items)}
  {:else if desk.silent}
    <h2 tabindex="-1" bind:this={desk.heading}>{t('list.silent')}</h2>
    <div>
      <Button
        variant="secondary"
        onclick={() => {
          desk.clear();
          void desk.load();
        }}
      >
        {t('list.retry')}
      </Button>
    </div>
  {:else}
    <p tabindex="-1" bind:this={desk.heading}>{t('list.loading')}</p>
  {/if}
  <StatusMessage kind="status" tone="ok" message={desk.result?.() ?? ''} />
  <StatusMessage kind="alert" message={desk.notice?.() ?? ''} />
</div>

<style>
  .desk {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
    width: 100%;
    /* Names of tokens and accounts, links and secrets are long words. */
    overflow-wrap: anywhere;
  }

  p,
  h2 {
    margin: 0;
  }

  h2 {
    font-size: var(--k-text-xl);
    font-weight: 500;
  }
</style>
