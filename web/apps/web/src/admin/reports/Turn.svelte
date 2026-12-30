<script lang="ts" generics="Item">
  import { Button } from '@mozra-the-great/kern';
  import type { Desk } from '../../account/desk/desk.svelte.ts';
  import { t } from '../../i18n/pages/reports.ts';
  import type { Start } from '../reports.ts';

  /** The buttons below a list that has more than one page. */
  interface Props {
    desk: Desk<Item>;
    /** Where the pages before this one ended: the last one is the start of this page. */
    starts: readonly number[];
    next: Start;
    /** Shows the page behind the last one of these. */
    onturn: (to: readonly number[]) => Promise<void>;
  }

  let { desk, starts, next, onturn }: Props = $props();
</script>

{#if starts.length > 0 || next !== undefined}
  <div>
    <Button
      variant="secondary"
      disabled={starts.length === 0}
      onclick={() => void desk.run(() => onturn(starts.slice(0, -1)))}
    >
      {t('admin.people.previous')}
    </Button>
    <Button
      variant="secondary"
      disabled={next === undefined}
      onclick={() =>
        void desk.run(async () => {
          if (next !== undefined) {
            await onturn([...starts, next]);
          }
        })}
    >
      {t('admin.people.next')}
    </Button>
  </div>
{/if}

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    gap: var(--k-space-3);
  }
</style>
