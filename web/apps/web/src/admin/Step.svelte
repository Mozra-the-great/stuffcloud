<script lang="ts" generics="Item">
  import type { Snippet } from 'svelte';
  import type { Desk } from './desk.svelte.ts';

  /** One step of a page with a list: a heading that takes the focus, and what belongs to it. */
  interface Props {
    desk: Desk<Item>;
    title: string;
    children: Snippet;
  }

  let { desk, title, children }: Props = $props();
</script>

<div>
  <h2 tabindex="-1" bind:this={desk.heading}>{title}</h2>
  {@render children()}
</div>

<style>
  div {
    display: flex;
    flex-direction: column;
    gap: var(--k-space-5);
  }

  h2 {
    margin: 0;
    font-size: var(--k-text-xl);
    font-weight: 500;
  }

  div > :global(p) {
    margin: 0;
    max-width: var(--k-prose-measure);
  }
</style>
