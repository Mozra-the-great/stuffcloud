<script lang="ts">
  import { Collapsible } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import AccountForm from '../account/pages/AccountForm.svelte';
  import { t } from '../i18n/pages/admin.ts';
  import { filtersText, type NamedFilter } from './filters.ts';

  /** The filters of a long list. They are closed at first, so that the list is what comes first; what it was filtered by stays named. */
  interface Props {
    label: string;
    open: boolean;
    /** What the list that is shown was found with. */
    filters: readonly NamedFilter[];
    check: () => string | undefined;
    send: () => Promise<string | undefined>;
    children: Snippet;
  }

  let { label, open = $bindable(), filters, check, send, children }: Props = $props();

  const uid = $props.id();
  const active = $derived(filtersText(filters));
</script>

<Collapsible bind:open>
  {#snippet trigger()}
    <span id="{uid}-label">{label}</span>
    {#if active !== undefined}
      <span class="active">{active}</span>
    {/if}
  {/snippet}
  <AccountForm
    labelledby="{uid}-label"
    submit={t('admin.people.show')}
    working={t('factor.working')}
    {check}
    {send}
  >
    {@render children()}
  </AccountForm>
</Collapsible>

<style>
  .active {
    display: block;
    font-size: var(--k-text-sm);
    font-weight: 400;
    color: var(--k-fg-muted);
  }
</style>
