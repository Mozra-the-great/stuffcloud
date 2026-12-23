<script lang="ts">
  import { Table } from '@mozra-the-great/kern';
  import { t } from '../i18n/pages/admin.ts';
  import type { Difference } from './compare.ts';

  /** Two versions of a settings group next to each other: the lines that differ. */
  interface Props {
    caption: string;
    before: string;
    after: string;
    rows: readonly Difference[];
  }

  let { caption, before, after, rows }: Props = $props();
</script>

<Table
  stack
  {caption}
  columns={[
    { key: 'name', label: t('admin.field'), rowHeader: true },
    { key: 'before', label: before },
    { key: 'after', label: after },
  ]}
  rows={rows.map((row) => ({ name: t(row.label), before: row.before, after: row.after }))}
/>
