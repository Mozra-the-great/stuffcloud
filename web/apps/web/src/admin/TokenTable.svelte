<script lang="ts">
  import { Table } from '@mozra-the-great/kern';
  import type { Snippet } from 'svelte';
  import { i18n } from '../i18n/index.ts';
  import { t } from '../i18n/pages/admin.ts';
  import type { ApiToken } from './tokens.ts';

  /** API tokens as a table: whose they are, what they may do and until when. */
  interface Props {
    caption: string;
    /** The heading above the table says it already. */
    captionHidden?: boolean;
    tokens: readonly ApiToken[];
    /** The buttons of a row. */
    actions?: Snippet<[token: ApiToken]>;
  }

  let { caption, captionHidden = false, tokens, actions }: Props = $props();

  const dateText = (date: Date | undefined): string =>
    date === undefined
      ? t('admin.token.never')
      : i18n.date(date, { dateStyle: 'medium', timeStyle: 'short' });
</script>

<Table
  stack
  {caption}
  {captionHidden}
  empty={t('admin.token.none')}
  columns={[
    { key: 'name', label: t('admin.token.name'), rowHeader: true },
    { key: 'owner', label: t('admin.token.owner') },
    { key: 'prefix', label: t('admin.token.prefix'), mono: true },
    { key: 'scopes', label: t('admin.token.scopes') },
    { key: 'expires', label: t('admin.list.expires') },
    { key: 'used', label: t('admin.token.used') },
    ...(actions === undefined
      ? []
      : [{ key: 'token' as const, label: t('admin.list.actions'), labelHidden: true }]),
  ]}
  rows={tokens.map((token) => ({
    name: token.name,
    owner: token.owner,
    prefix: token.prefix,
    scopes: token.scopes.join(', '),
    expires: dateText(token.expires),
    used: dateText(token.used),
    token,
  }))}
>
  {#snippet cell({ row, column, value })}
    {#if column.key === 'token'}
      {@render actions?.(row.token)}
    {:else}
      {value}
    {/if}
  {/snippet}
</Table>
