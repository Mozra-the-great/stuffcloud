<script lang="ts">
  import { Table } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import { t } from '../../i18n/pages/tokens.ts';
  import { endText, rightsText } from './token-form.ts';
  import type { ApiToken } from './tokens.ts';

  /** API tokens as a table: whose they are, what they may do and until when. */
  interface Props {
    caption: string;
    /** The heading above the table says it already. */
    captionHidden?: boolean;
    tokens: readonly ApiToken[];
    /** Whose page it is: a column names the accounts only when a token belongs to another one. */
    login?: string | undefined;
    /** The buttons of a row. */
    actions?: Snippet<[token: ApiToken]>;
  }

  let { caption, captionHidden = false, tokens, login, actions }: Props = $props();

  const owned = $derived(login === undefined || tokens.some(({ owner }) => owner !== login));
</script>

<Table
  stack
  {caption}
  {captionHidden}
  empty={t('token.none')}
  columns={[
    { key: 'name', label: t('token.name'), rowHeader: true },
    ...(owned ? [{ key: 'owner' as const, label: t('token.owner') }] : []),
    { key: 'prefix', label: t('token.prefix'), mono: true },
    { key: 'scopes', label: t('token.scopes') },
    { key: 'created', label: t('list.created') },
    { key: 'used', label: t('token.used') },
    { key: 'expires', label: t('list.expires') },
    ...(actions === undefined
      ? []
      : [{ key: 'token' as const, label: t('list.actions'), labelHidden: true }]),
  ]}
  rows={tokens.map((token) => ({
    name: token.name,
    owner: token.owner,
    prefix: token.prefix,
    scopes: rightsText(token.scopes),
    created: endText(token.created),
    expires: endText(token.expires),
    used: endText(token.used),
    token,
  }))}
>
  {#snippet cell({ row, column, value })}
    {#if column.key === 'token'}
      {@render actions?.(row.token)}
    {:else if column.key === 'name' || column.key === 'owner' || column.key === 'prefix'}
      <span class="word" class:prefix={column.key === 'prefix'}>{value}</span>
    {:else}
      {value}
    {/if}
  {/snippet}
</Table>

<style>
  /* A name may be long and has to break somewhere, but a short one stays in one piece. */
  .word {
    display: inline-block;
    min-width: 8ch;
  }

  .prefix {
    min-width: 12ch;
  }
</style>
